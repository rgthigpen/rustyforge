// Neon: how the table, the turn line, arrows and the main button are drawn. The layout (table.js) says where the
// crack runs and where everything lies; this only draws it. The table is dark glass of a city at night with a circuit
// etched in it; the turn line is a light tube. Another skin replaces this file and skin.css.
"use strict";

window.Skin = (() => {
  const MAGENTA = "#ff2a8a", PINK = "#ff4fd8", CYAN = "#2de2ff", ICE = "#7df9ff", VIOLET = "#9b5cff";

  const line = (pts) => "M" + pts.map((q) => Math.round(q[0]) + " " + Math.round(q[1])).join("L");
  const path = (d, stroke, w, o = 1) =>
    `<path d="${d}" stroke="${stroke}" stroke-width="${w}" opacity="${o}"></path>`;

  const open = (W, H, [px, py]) =>
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W + 2 * px}" height="${H + 2 * py}" viewBox="${-px} ${-py} ${W + 2 * px} ${H + 2 * py}">`;

  // the same table every time: what is left to chance is always the same chance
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

  // the glass: indigo, with the glow of signs on it that are out of sight, rain, an etched circuit and a grid,
  // darker towards the edges
  function glass(W, H, pad) {
    const x0 = -pad[0], y0 = -pad[1], w = W + 2 * pad[0], h = H + 2 * pad[1];
    const all = `x="${x0}" y="${y0}" width="${w}" height="${h}"`;
    const rnd = dice(77);
    // streaks: the reflections of tubes on wet ground, long and soft
    const streaks = [0, 1, 2, 3, 4, 5, 6].map((i) => {
      const sx = x0 + w * (0.07 + 0.135 * i + 0.04 * rnd()), sw = 8 + rnd() * 16, sh = h * (0.35 + 0.35 * rnd()), sy = y0 + (h - sh) * rnd();
      return `<rect x="${sx.toFixed(0)}" y="${sy.toFixed(0)}" width="${sw.toFixed(0)}" height="${sh.toFixed(0)}" fill="url(#ng-${i % 3})" opacity="${(0.1 + 0.1 * rnd()).toFixed(2)}"></rect>`;
    });
    // the circuit: traces that run straight and turn at 45 degrees, ending in pads
    const grid = 36, traces = [];
    for (let n = 0; n < 46; n++) {
      let x = x0 + Math.round((rnd() * w) / grid) * grid, y = y0 + Math.round((rnd() * h) / grid) * grid;
      let dx = rnd() < 0.5 ? 1 : 0, dy = dx ? 0 : 1;
      const pts = [[x, y]];
      for (let k = 0, steps = 3 + Math.floor(rnd() * 5); k < steps; k++) {
        const len = grid * (1 + Math.floor(rnd() * 4));
        x += dx * len; y += dy * len; pts.push([x, y]);
        if (rnd() < 0.55) { const t = rnd() < 0.5 ? 1 : -1; x += t * grid; y += (dx ? 1 : 1) * grid * (rnd() < 0.5 ? 1 : -1); pts.push([x, y]); }
        [dx, dy] = [dy ? 1 : 0, dx ? 1 : 0];
        if (rnd() < 0.3) { dx = -dx; dy = -dy; }
      }
      const tone = n % 3 === 0 ? "rgba(255, 79, 216, .11)" : n % 3 === 1 ? "rgba(125, 249, 255, .1)" : "rgba(155, 92, 255, .14)";
      const end = pts[pts.length - 1];
      traces.push(`<path d="M${pts.map((q) => q[0] + " " + q[1]).join("L")}" stroke="${tone}" stroke-width="1.4" fill="none" stroke-linejoin="round"></path><circle cx="${end[0]}" cy="${end[1]}" r="3.2" stroke="${tone}" stroke-width="1.4" fill="none"></circle><circle cx="${pts[0][0]}" cy="${pts[0][1]}" r="1.6" fill="${tone}"></circle>`);
    }
    // rain: short bright specks
    const rain = [];
    for (let n = 0; n < 220; n++) {
      const px = x0 + rnd() * w, py = y0 + rnd() * h;
      rain.push(`<ellipse cx="${px.toFixed(0)}" cy="${py.toFixed(0)}" rx="${(0.7 + rnd() * 0.9).toFixed(1)}" ry="${(2 + rnd() * 4).toFixed(1)}" fill="rgba(190, 225, 255, ${(0.06 + rnd() * 0.1).toFixed(2)})"></ellipse>`);
    }
    return `${open(W, H, pad)}<defs>
<linearGradient id="night" x1="0" y1="0" x2="0.15" y2="1"><stop offset="0" stop-color="#150f2f"/><stop offset="0.45" stop-color="#0d0a1f"/><stop offset="1" stop-color="#07050f"/></linearGradient>
${[MAGENTA, CYAN, VIOLET].map((c, i) => `<linearGradient id="ng-${i}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${c}" stop-opacity="0"/><stop offset="0.35" stop-color="${c}" stop-opacity="1"/><stop offset="0.7" stop-color="${c}" stop-opacity="0.35"/><stop offset="1" stop-color="${c}" stop-opacity="0"/></linearGradient>`).join("")}
<radialGradient id="pool-a" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="${MAGENTA}" stop-opacity="0.34"/><stop offset="1" stop-color="${MAGENTA}" stop-opacity="0"/></radialGradient>
<radialGradient id="pool-b" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="${CYAN}" stop-opacity="0.26"/><stop offset="1" stop-color="${CYAN}" stop-opacity="0"/></radialGradient>
<radialGradient id="pool-c" cx="0.5" cy="0.5" r="0.5"><stop offset="0" stop-color="${VIOLET}" stop-opacity="0.26"/><stop offset="1" stop-color="${VIOLET}" stop-opacity="0"/></radialGradient>
<radialGradient id="edge" cx="0.5" cy="0.5" r="0.72"><stop offset="0.45" stop-color="#010003" stop-opacity="0"/><stop offset="1" stop-color="#010003" stop-opacity="0.82"/></radialGradient>
<pattern id="grid" width="${grid}" height="${grid}" patternUnits="userSpaceOnUse"><path d="M${grid} 0V${grid}M0 ${grid}H${grid}" stroke="rgba(125, 249, 255, .045)" stroke-width="1" fill="none"/></pattern>
<filter id="wet" filterUnits="userSpaceOnUse" ${all}><feGaussianBlur stdDeviation="5"/></filter>
<filter id="grain" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.85" numOctaves="2" seed="9"/><feColorMatrix type="matrix" values="0 0 0 0 0.7  0 0 0 0 0.8  0 0 0 0 1  0 0 0 0.8 -0.34"/></filter>
</defs>
<rect ${all} fill="url(#night)"></rect>
<ellipse cx="${x0 + w * 0.14}" cy="${y0 + h * 0.9}" rx="${w * 0.3}" ry="${h * 0.22}" fill="url(#pool-a)"></ellipse>
<ellipse cx="${x0 + w * 0.88}" cy="${y0 + h * 0.12}" rx="${w * 0.26}" ry="${h * 0.2}" fill="url(#pool-b)"></ellipse>
<ellipse cx="${x0 + w * 0.55}" cy="${y0 + h * 0.58}" rx="${w * 0.3}" ry="${h * 0.16}" fill="url(#pool-c)"></ellipse>
<g filter="url(#wet)">${streaks.join("")}</g>
<rect ${all} fill="url(#grid)"></rect>
<g fill="none">${traces.join("")}</g>
${rain.join("")}
<rect ${all} filter="url(#grain)" opacity="0.1"></rect>
<rect ${all} fill="url(#edge)"></rect></svg>`;
  }

  // lines with a filter over them that is only as big as they are, since its cost is its size: `lines` are
  // [points, color, width, opacity]
  let many = 0;
  function filtered(lines, reach, effect) {
    if (!lines.length) return "";
    const xs = lines.flatMap((l) => l[0].map((q) => q[0])), ys = lines.flatMap((l) => l[0].map((q) => q[1]));
    const x = Math.min(...xs) - reach, y = Math.min(...ys) - reach;
    const id = "f" + (many = (many + 1) % 100);
    return `<filter id="${id}" filterUnits="userSpaceOnUse" x="${x}" y="${y}" width="${Math.max(...xs) + reach - x}" height="${Math.max(...ys) + reach - y}">${effect}</filter>
<g fill="none" stroke-linecap="round" stroke-linejoin="round" filter="url(#${id})">${lines.map(([pts, c, w, o]) => path(line(pts), c, w, o)).join("")}</g>`;
  }
  const bloom = (lines) => filtered(lines, 100, `<feGaussianBlur stdDeviation="15"/>`);
  const halo = (lines) => filtered(lines, 40, `<feGaussianBlur stdDeviation="5"/>`);
  // lines that need no filter
  const plain = (lines) => `<g fill="none" stroke-linecap="round" stroke-linejoin="round">${lines.filter(Boolean).map(([pts, c, w, o]) => path(line(pts), c, w, o)).join("")}</g>`;

  // a tube of glass that is not lit: a dark core with a glint along its edge
  const tube = (pts, w) => [
    [pts, "#8a7bff", w + 3, 0.22],
    [pts, "#02010a", w],
    [pts.map(([x, y]) => [x, y - w * 0.28]), "#ffffff", 1.4, 0.07],
  ];

  // the table: plates for the opponents; the light tube of the turn, lit up to the step the turn is in. A drawing is
  // its glass (`base`) and what lies on it (`over`), see steel.js
  function table(g) {
    const W = g.W, H = g.H;
    // "fill window": the glass and its tube run past the table as far as the window does, so that a window of any
    // shape is covered while the table itself keeps its shape
    const pad = g.fill || [0, 0];
    if (pad[0]) {
      const first = g.crack[0], end = g.crack[g.crack.length - 1];
      const slope = (end[1] - first[1]) / (end[0] - first[0]);
      g.crack = [[first[0] - pad[0], first[1] - slope * pad[0]], ...g.crack, [end[0] + pad[0], end[1] + slope * pad[0]]];
    }
    const tints = [0.3, 0.14, 0.38, 0.22];
    const plates = g.plates.map((p, i) => {
      const d = line(p.pts) + "Z";
      return `<path d="${d}" fill="${p.active ? MAGENTA : "#000000"}" opacity="${p.active ? 0.07 : tints[i % tints.length]}"></path>`
        + `<path d="${d}" fill="none" stroke="${p.active ? MAGENTA : ICE}" stroke-width="${p.active ? 2.5 : 1.5}" stroke-linejoin="round" opacity="${p.active ? 0.6 : 0.1}"></path>`;
    }).join("");
    const edges = g.plates.filter((p) => p.active).map((p) => bloom([[[...p.pts, p.pts[0]], MAGENTA, 8, 0.5]]));
    const upTo = (x) => g.crack.filter((q) => q[0] <= x).concat([[x, g.crackY(x)]]);
    const from = (a, b) => [[a, g.crackY(a)], ...g.crack.filter((q) => q[0] > a && q[0] < b), [b, g.crackY(b)]];
    const lit = from(g.warm, g.hot), here = [g.hot, g.crackY(g.hot)];
    const glows = [bloom([[from(Math.max(-20, g.warm - 40), g.hot + 30), MAGENTA, 46, 0.55], [lit, CYAN, 70, 0.14]]), ...g.forks.filter((f) => f.active).map((f) => bloom([[f.pts, MAGENTA, 26, 0.5]]))];
    const forks = g.forks.map((f) => plain(tube(f.pts, 12)) + (f.active ? plain([[f.pts, MAGENTA, 7], [f.pts, "#ffd6ee", 3.5], [f.pts, "#ffffff", 1.6]]) : ""));
    // done is dark glass with the faintest filament, the step now is the brightest thing on the table, what is to come
    // is a thin line
    const tubes = plain([
      ...tube(g.crack, 17),
      [upTo(g.warm), MAGENTA, 2, 0.28],
      [g.crack.filter((q) => q[0] >= g.hot).length ? from(g.hot, g.crack[g.crack.length - 1][0]) : null, CYAN, 2.2, 0.5],
    ].map((l) => (l && l[0] ? l : null)));
    const now = plain([[lit, MAGENTA, 11], [lit, PINK, 7, 0.9], [lit, "#ffe2f3", 4.5], [lit, "#ffffff", 2.2]]);
    const head = `<circle cx="${here[0]}" cy="${here[1]}" r="34" fill="url(#hot-a)"></circle><circle cx="${here[0]}" cy="${here[1]}" r="9" fill="#ffffff"></circle>`;
    const defs = `<defs><radialGradient id="hot-a"><stop offset="0" stop-color="#ffffff" stop-opacity="0.9"/><stop offset="0.25" stop-color="${PINK}" stop-opacity="0.7"/><stop offset="1" stop-color="${MAGENTA}" stop-opacity="0"/></radialGradient></defs>`;
    many = 0;
    return { W, H, pad, base: glass(W, H, pad), over: `${open(W, H, pad)}${defs}${plates}${edges.join("")}${glows.join("")}${forks.join("")}${tubes}${now}${head}</svg>` };
  }

  // a beam of light with a bright core, ending in a head: magenta for what attacks and what is cast, cyan for blocks
  function arrow(from, bend, to, width, kind) {
    const at = (t) => [0, 1].map((k) => (1 - t) * (1 - t) * from[k] + 2 * t * (1 - t) * bend[k] + t * t * to[k]);
    const far = Math.hypot(to[0] - from[0], to[1] - from[1]) + 1, head = Math.min(width * 3.1, far * 0.55), neck = 1 - head / far;
    const unit = (a, b) => { const x = b[0] - a[0], y = b[1] - a[1], n = Math.hypot(x, y) || 1; return [x / n, y / n]; };
    const spine = Array.from({ length: 17 }, (_, i) => at((neck * i) / 16));
    const end = spine[16], u = unit(end, to), n = [-u[1], u[0]];
    const d = "M" + spine.map((q) => q[0].toFixed(1) + " " + q[1].toFixed(1)).join("L");
    const tones = { hot: [MAGENTA, PINK, "#ffe9f6"], steel: ["#1d8dff", ICE, "#ffffff"] }[kind];
    const corner = (s) => [end[0] + n[0] * s * width * 1.15, end[1] + n[1] * s * width * 1.15];
    const tip = `M${corner(-1).map((v) => v.toFixed(1)).join(" ")}L${to[0].toFixed(1)} ${to[1].toFixed(1)}L${corner(1).map((v) => v.toFixed(1)).join(" ")}L${(end[0] - u[0] * width * 0.2).toFixed(1)} ${(end[1] - u[1] * width * 0.2).toFixed(1)}Z`;
    const beam = (w, c, o) => `<path d="${d}" stroke="${c}" stroke-width="${w}" opacity="${o}" fill="none" stroke-linecap="round" stroke-linejoin="round"></path>`;
    return `<g>${beam(width * 2.6, tones[0], 0.12)}${beam(width * 1.7, tones[0], 0.22)}${beam(width * 0.95, tones[1], 0.9)}${beam(width * 0.36, tones[2], 1)}`
      + `<path d="${tip}" fill="${tones[0]}" stroke="${tones[0]}" stroke-width="${width * 0.9}" stroke-opacity="0.22" stroke-linejoin="round"></path>`
      + `<path d="${tip}" fill="${tones[1]}" stroke="${tones[2]}" stroke-width="1.6" stroke-linejoin="round"></path>`
      + `<circle cx="${from[0]}" cy="${from[1]}" r="${width * 0.95}" fill="${tones[0]}" opacity="0.28"></circle><circle cx="${from[0]}" cy="${from[1]}" r="${width * 0.42}" fill="${tones[2]}"></circle></g>`;
  }

  // a plane, on its side with a swirl of its own, `size` wide: for the planes of a planar deck
  const planeIcon = (size) => `<svg class="plane-icon" width="${size}" height="${Math.round(size * 0.72)}" viewBox="0 0 64 46" aria-hidden="true"><rect x="2" y="2" width="60" height="42" rx="5" fill="none" stroke-width="3"></rect><path d="M32 12c9 0 14 7 11 13s-12 6-14 1 3-9 8-7" fill="none" stroke-width="3" stroke-linecap="round"></path></svg>`;

  // the tick that says a plane is in the deck, `size` square
  const tick = (size) => `<svg class="plane-tick-mark" width="${size}" height="${size}" viewBox="0 0 26 26" aria-hidden="true"><circle cx="13" cy="13" r="12"></circle><path d="M7 13.5l4 4 8-9" fill="none" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the slab of the menus: the same glass, with its tube and plates and the light in it, from what the layout says:
  // `crack` (the line), `forks` (more tubes), `plates` ({pts, shade}), `warm`, `hot` and `white` (the parts of the
  // tube that are lit, ever brighter), `glows` ({pts, w, o}: light under the glass), `sparks` ([x, y, r, hot]); without
  // anything, plain glass. `part` draws only some of it, as pictures that lie over each other, in this order: "metal" is
  // the glass with its plates, "glow" the light under it, "forks" the other tubes, "crack" the tube itself with its
  // sparks. All but the first are on nothing, so that those that belong to one tube can slide together
  function slab(s = {}) {
    const W = 1440, H = s.h ?? 900, pad = [0, 0];
    const only = s.part, has = (k) => !only || only === k;
    const base = has("metal") ? glass(W, H, pad) : null;
    if (!s.crack) return { W, H, pad, base };
    const plates = !has("metal") ? [] : (s.plates ?? []).map((p) => `<path d="${line(p.pts)}Z" fill="#000000" opacity="${p.shade}"></path><path d="${line(p.pts)}Z" fill="none" stroke="${ICE}" stroke-width="1.5" opacity="0.09"></path>`).join("");
    const cut = s.cut ?? 18;
    // `warm`, `hot` and `white` are one line, or several apart
    const each = (x) => (!x?.length ? [] : Array.isArray(x[0][0]) ? x : [x]);
    const tubes = [
      ...tube(s.crack, cut - 1),
      ...each(s.warm).map((l) => [l, "#c21d7a", 6, 0.9]),
      ...each(s.hot).map((l) => [l, MAGENTA, 8]),
      ...each(s.white).map((l) => [l, "#ffffff", 3]),
    ];
    const sparks = !has("crack") ? "" : (s.sparks ?? []).map(([x, y, r, hot]) => `<circle cx="${x}" cy="${y}" r="${r * 3.2}" fill="${MAGENTA}" opacity="0.28"></circle><circle cx="${x}" cy="${y}" r="${r}" fill="${hot ? "#ffffff" : PINK}"></circle>`).join("");
    const glows = !has("glow") ? "" : (s.glows ?? []).map((g) => bloom([[g.pts, MAGENTA, g.w, g.o]])).join("");
    const forks = !has("forks") ? "" : (s.forks ?? []).map((f) => plain(tube(f, cut - 6))).join("");
    const over = `${open(W, H, pad)}${plates}${glows}${forks}${has("crack") ? plain(tubes) : ""}${sparks}</svg>`;
    many = 0;
    return { W, H, pad, base, over };
  }

  // the main button: a lit sign, a plate of dark glass whose word glows magenta; `w` by `h`, it hugs its word, so it is
  // sized to it (`fit`)
  function billet(w = 268, h = Math.round((w * 136) / 268)) {
    const c = Math.round(h * 0.24), i = 2.5;
    const plate = `M${c} ${i}H${w - i}V${h - c}L${w - c} ${h - i}H${i}V${c}Z`;
    return `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true" style="position:absolute;left:0;top:0;overflow:visible">
<defs><radialGradient id="sign" cx="0.5" cy="0.5" r="0.62"><stop offset="0" stop-color="${MAGENTA}" stop-opacity="0.42"/><stop offset="1" stop-color="${MAGENTA}" stop-opacity="0"/></radialGradient></defs>
<path d="${plate}" fill="#0a0618" fill-opacity="0.92"></path>
<path d="${plate}" fill="url(#sign)"></path>
<g fill="none" stroke-linejoin="round"><path d="${plate}" stroke="${MAGENTA}" stroke-width="14" opacity="0.1"></path><path d="${plate}" stroke="${MAGENTA}" stroke-width="8" opacity="0.2"></path><path d="${plate}" stroke="${MAGENTA}" stroke-width="3.6"></path><path d="${plate}" stroke="#ffe2f3" stroke-width="1.4"></path></g></svg>`;
  }

  // how big a billet is for a word at a size: the word and a little light around it
  let ruler = null;
  function fit(text, size) {
    ruler = ruler ?? document.createElement("canvas").getContext("2d");
    ruler.font = `800 ${size}px Orbitron, sans-serif`;
    const width = ruler.measureText(text).width + String(text).length * size * 0.06;
    return { w: Math.round(width + size * 0.9), h: Math.round(size * 1.3) };
  }

  const eye = `<svg width="30" height="20" viewBox="0 0 30 20" class="eye"><path d="M2 10C7 3 23 3 28 10C23 17 7 17 2 10Z" stroke-width="2.4" stroke-linejoin="round"></path><circle cx="15" cy="10" r="4.2"></circle></svg>`;

  // the handle on the tube of the deck builder: a cut plate of glass with an arrow, down to pull the results over the deck and up to push them back
  const handle = (pulled) => `<svg width="84" height="44" viewBox="0 0 84 44" class="handle" aria-hidden="true"><path class="grip" d="M14 4H72L80 12V32L72 40H14L4 32V12Z" stroke-width="2.4" stroke-linejoin="round"></path><path class="rim" d="M16 8H68" stroke-width="1.6"></path><path class="arrow" d="${pulled ? "M28 28L42 16 56 28" : "M28 16L42 28 56 16"}" stroke-width="4.5" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the crown on a card that may lead a Commander deck, a button's face; lit once the card leads
  const crown = (on) => `<svg width="44" height="44" viewBox="0 0 44 44" class="crown${on ? " on" : ""}" aria-hidden="true"><circle class="disc" cx="22" cy="22" r="15" stroke-width="2.5"></circle><path class="cr" d="M13 28L12 16 18 21 22 13 26 21 32 16 31 28Z" stroke-width="1.2" stroke-linejoin="round"></path></svg>`;

  // the hourglass on a card that is not yet ready, in the box of the card's mark
  const hourglass = `<svg viewBox="0 0 30 30" width="100%" height="100%" aria-hidden="true"><path d="M10 8h10M10 22h10M11 8c0 5 8 5 8 7s-8 2-8 7M19 8c0 5-8 5-8 7s8 2 8 7" fill="none" stroke="#c9fbff" stroke-width="2" stroke-linecap="round"></path></svg>`;
  // the seal of an effect in the command zone, and the spark on a permanent that something is at work on
  const seal = `<svg viewBox="0 0 100 100" aria-hidden="true"><circle class="seal-disc" cx="50" cy="50" r="47"></circle><circle class="seal-ring" cx="50" cy="50" r="40"></circle><path class="seal-rays" d="M87.0 50.0L77.0 50.0M84.2 64.2L78.6 61.9M76.2 76.2L69.1 69.1M64.2 84.2L61.9 78.6M50.0 87.0L50.0 77.0M35.8 84.2L38.1 78.6M23.8 76.2L30.9 69.1M15.8 64.2L21.4 61.9M13.0 50.0L23.0 50.0M15.8 35.8L21.4 38.1M23.8 23.8L30.9 30.9M35.8 15.8L38.1 21.4M50.0 13.0L50.0 23.0M64.2 15.8L61.9 21.4M76.2 23.8L69.1 30.9M84.2 35.8L78.6 38.1"></path><path class="seal-star" d="M50 20Q53 47 80 50Q53 53 50 80Q47 53 20 50Q47 47 50 20Z"></path></svg>`;
  const spark = `<svg viewBox="0 0 30 30" width="100%" height="100%" aria-hidden="true"><path d="M15 4L18 12 26 15 18 18 15 26 12 18 4 15 12 12Z"></path></svg>`;

  // the magnifying glass of a search field, `size` square; `cls` and `style` are for the layout
  const lens = (size, cls = "", style = "") => `<svg${cls ? ` class="${cls}"` : ""} width="${size}" height="${size}" viewBox="0 0 34 34" aria-hidden="true"${style ? ` style="${style}"` : ""}><circle cx="14" cy="14" r="10" fill="none" stroke-width="3"></circle><path d="M22 22l9 9" stroke-width="4" stroke-linecap="round"></path></svg>`;

  // the light that runs along the tube where the deck builder is lit; `style` is where it lies and how big it is
  const ember = (style) => `<svg class="dk-ember" viewBox="0 0 100 40" preserveAspectRatio="none" aria-hidden="true" style="${style}"><path d="M-3 31H14L22 23H40L48 15H66L74 9H103" fill="none" stroke="#ff9ee8" stroke-width="2.4" stroke-linejoin="round" vector-effect="non-scaling-stroke"></path><path d="M40 23V33M66 15V5" fill="none" stroke="#ff4fd8" stroke-width="1.8" stroke-linejoin="round" vector-effect="non-scaling-stroke"></path></svg>`;

  // the arrow that goes on in the deck builder and the draft; `style` is where it lies and which way it points
  const next = (style) => `<svg class="lm-arrow" width="44" height="28" viewBox="0 0 44 28" aria-hidden="true" style="${style}"><path d="M5 14H37M26 4L38 14 26 24" fill="none" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the mark in the deck builder that swaps piles for every card by itself (`apart` is what shows now): it draws the other
  const deckView = (apart) => {
    const box = ([x, y, h, w]) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="0"/>`;
    const piles = [[3, 3, 5, 14], [3, 10, 5, 14], [3, 17, 14, 14], [21, 3, 5, 14], [21, 10, 21, 14]];
    const each = [2, 14, 26].flatMap((x) => [[x, 3, 13, 9], [x, 19, 13, 9]]);
    return `<svg width="38" height="34" viewBox="0 0 38 34" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="miter" aria-hidden="true">${(apart ? piles : each).map(box).join("")}</svg>`;
  };

  // the table in the settings, as a small picture: the tube with its light
  const shape = () => `<svg width="100%" height="102" viewBox="0 0 100 102" preserveAspectRatio="none" aria-hidden="true" style="display:block"><path d="M0 58L18 54 34 57 52 50 70 52 86 46 100 45" fill="none" stroke="#02010a" stroke-width="5" vector-effect="non-scaling-stroke"></path><path d="M0 58L18 54 34 57" fill="none" stroke="#ff2a8a" stroke-width="3" vector-effect="non-scaling-stroke"></path><path d="M0 58L18 54 34 57" fill="none" stroke="#ffffff" stroke-width="1.2" vector-effect="non-scaling-stroke"></path><path d="M52 50L70 52 86 46 100 45" fill="none" stroke="#2de2ff" stroke-width="1.2" opacity=".6" vector-effect="non-scaling-stroke"></path></svg>`;

  // the foil of a booster, by the code of its set (a dark glass one for none)
  function foil(code) {
    if (code == null) return "#1b1540";
    let h = 7;
    for (const ch of code) h = (h * 31 + ch.charCodeAt(0)) % 360;
    return `hsl(${h} 55% 24%)`;
  }

  // a booster: crimped at both ends, in `foil` with a hologram over it; its set's art is laid over its front by limited.js
  const PACK = "M4 0l6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 4 5V227l-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-4-5Z";
  const pack = (color) => `<svg width="100%" height="100%" viewBox="-5 0 150 232" preserveAspectRatio="none" aria-hidden="true"><defs><linearGradient id="holo" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${MAGENTA}" stop-opacity=".55"/><stop offset=".3" stop-color="${CYAN}" stop-opacity=".45"/><stop offset=".55" stop-color="${VIOLET}" stop-opacity=".5"/><stop offset=".8" stop-color="#ffb547" stop-opacity=".3"/><stop offset="1" stop-color="${CYAN}" stop-opacity=".5"/></linearGradient></defs><path d="${PACK}" fill="${color}" stroke="#05040c" stroke-width="3"></path><path d="${PACK}" fill="url(#holo)"></path><path d="M3 18H139M1 214H138" stroke="#7df9ff" stroke-opacity=".5" stroke-width="1.5"></path><path d="M14 0L44 0 18 232H4Z" fill="#fff" opacity=".14"></path><path d="M120 0H132L112 232H98Z" fill="#fff" opacity=".1"></path><path d="${PACK}" fill="none" stroke="#7df9ff" stroke-opacity=".55" stroke-width="1.2"></path></svg>`;

  // a round picture of a player: the art of a card, with the ring that the skin draws round it
  const avatar = (size) => `<svg width="${size}" height="${size}" viewBox="0 0 100 100" aria-hidden="true"><circle cx="50" cy="50" r="46" fill="none" stroke="#02010a" stroke-width="8"></circle><circle cx="50" cy="50" r="47" fill="none" stroke="#2de2ff" stroke-width="2"></circle><path d="M14 72A42 42 0 0 0 66 91" fill="none" stroke="#ff2a8a" stroke-width="3" stroke-linecap="round"></path></svg>`;

  // the shape of the lines that part the screen, which the layout follows (see Anvil's): Neon's are straight and
  // level, at the height that the slanted line has in the middle (or at `at` of its way, 0 to 1)
  const lines = {
    shape: "straight", lean: 0, tilt: 1, act: 52,
    crack: (c0, slope, span, at = 0.5) => [c0 - slope * span * at, 0],
    jag: () => 0,
    flat: (pts) => { const y = pts.reduce((n, q) => n + q[1], 0) / pts.length; return pts.map(([x]) => [x, y]); },
  };


  // the planar die, a cube showing one of its sides on the right face: the walk, the chaos spiral, or blank
  const die = (side) => `<svg viewBox="0 0 56 56" aria-hidden="true"><path d="M28 5L51 17 28 29 5 17Z" fill="#241a45" stroke="#7df9ff" stroke-width="2.5" stroke-linejoin="round"></path><path d="M5 17L28 29V53L5 41Z" fill="#120d24" stroke="#7df9ff" stroke-width="2.5" stroke-linejoin="round"></path><path d="M51 17L28 29V53L51 41Z" fill="#120d24" stroke="#7df9ff" stroke-width="2.5" stroke-linejoin="round"></path>${side === "Chaos" ? '<path d="M39 36c-2-4-7-3-7 1s6 5 8 1" fill="none" stroke="#ff4fd8" stroke-width="2.4" stroke-linecap="round"></path>' : side === "Planeswalk" ? '<path d="M39 28L43 36 39 44 35 36Z" fill="none" stroke="#7df9ff" stroke-width="2.2" stroke-linejoin="round"></path>' : '<circle cx="39.5" cy="36" r="2.4" fill="#7df9ff"></circle>'}<circle cx="16" cy="32" r="2" fill="#7df9ff"></circle><circle cx="28" cy="16.5" r="2" fill="#7df9ff"></circle></svg>`;

  return { name: "neon", lines, table, slab, arrow, billet, fit, eye, handle, deckView, crown, hourglass, seal, spark, planeIcon, tick, die, glass: lens, ember, next, shape, foil, pack, avatar };
})();
