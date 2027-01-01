// Anvil: how the table, the turn line, arrows and the main button are drawn. The layout (table.js) says where the
// crack runs and where everything lies; this only draws it. Another skin replaces this file and skin.css.
"use strict";

window.Skin = (() => {
  const line = (pts) => "M" + pts.map((q) => Math.round(q[0]) + " " + Math.round(q[1])).join("L");
  const path = (d, stroke, w, o = 1) =>
    `<path d="${d}" stroke="${stroke}" stroke-width="${w}" opacity="${o}"></path>`;

  const open = (W, H, [px, py]) =>
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W + 2 * px}" height="${H + 2 * py}" viewBox="${-px} ${-py} ${W + 2 * px} ${H + 2 * py}">`;

  // the metal: hammered, scratched, darker towards the edges
  function metal(W, H, pad) {
    const all = `x="${-pad[0]}" y="${-pad[1]}" width="${W + 2 * pad[0]}" height="${H + 2 * pad[1]}"`;
    return `${open(W, H, pad)}<defs>
<filter id="hammered" x="0" y="0" width="100%" height="100%" color-interpolation-filters="sRGB"><feTurbulence type="turbulence" baseFrequency="0.011 0.013" numOctaves="1" seed="23" result="n"/><feGaussianBlur in="n" stdDeviation="2.5" result="b"/><feColorMatrix in="b" type="matrix" values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  1.6 0 0 0 0" result="h"/><feSpecularLighting in="h" surfaceScale="17" specularConstant="0.85" specularExponent="11" lighting-color="#c9cdd0" result="l"><feDistantLight azimuth="240" elevation="52"/></feSpecularLighting><feGaussianBlur in="l" stdDeviation="3.2"/></filter>
<filter id="scratched" x="0" y="0" width="100%" height="100%"><feTurbulence type="fractalNoise" baseFrequency="0.9 0.006" numOctaves="2" seed="4"/><feColorMatrix type="matrix" values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 0.9 -0.48"/></filter>
<linearGradient id="dusk" x1="0" y1="0" x2="0.25" y2="1"><stop offset="0" stop-color="#08090a" stop-opacity="0.6"/><stop offset="0.42" stop-color="#101213" stop-opacity="0.35"/><stop offset="1" stop-color="#0a0b0c" stop-opacity="0.6"/></linearGradient>
</defs>
<rect ${all} fill="#25282a"></rect>
<rect ${all} filter="url(#hammered)" opacity="0.42"></rect>
<rect ${all} filter="url(#scratched)" opacity="0.13"></rect>
<rect ${all} fill="url(#dusk)"></rect></svg>`;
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
  const rough = (lines) => filtered(lines, 40, `<feTurbulence type="fractalNoise" baseFrequency="0.035 0.05" numOctaves="3" seed="3" result="r"/><feDisplacementMap in="SourceGraphic" in2="r" scale="20" xChannelSelector="R" yChannelSelector="G"/>`);
  const soft = (lines) => filtered(lines, 130, `<feGaussianBlur stdDeviation="20"/>`);

  // the table: plates for the opponents; the crack, molten up to the step the turn is in. A drawing is its metal
  // (`base`) and what lies on it (`over`), see steel.js
  function table(g) {
    const W = g.W, H = g.H;
    // "fill window": the steel and its crack run past the table as far as the window does, so that a window of any
    // shape is covered while the table itself keeps its shape
    const pad = g.fill || [0, 0];
    if (pad[0]) {
      const first = g.crack[0], end = g.crack[g.crack.length - 1];
      const slope = (end[1] - first[1]) / (end[0] - first[0]);
      g.crack = [[first[0] - pad[0], first[1] - slope * pad[0]], ...g.crack, [end[0] + pad[0], end[1] + slope * pad[0]]];
    }
    const tints = [0.26, 0.1, 0.34, 0.18];
    const plates = g.plates.map((p, i) =>
      `<path d="${line(p.pts)}Z" fill="${p.active ? "#ff7a2a" : "#000000"}" opacity="${p.active ? 0.07 : tints[i % tints.length]}"></path>`).join("");
    const upTo = (x) => g.crack.filter((q) => q[0] <= x).concat([[x, g.crackY(x)]]);
    const from = (a, b) => [[a, g.crackY(a)], ...g.crack.filter((q) => q[0] > a && q[0] < b), [b, g.crackY(b)]];
    const glows = [soft([[upTo(g.hot), "#ff5a14", 40, 0.6]]), ...g.forks.filter((f) => f.active).map((f) => soft([[f.pts, "#ff5a14", 26, 0.5]]))];
    const forks = g.forks.map((f) => rough([[f.pts, "#040405", 18], ...(f.active ? [[f.pts, "#c2340c", 11], [f.pts, "#ff7d1c", 5]] : [])]));
    const crack = rough([
      [g.crack, "#040405", 18],
      [g.crack.map(([x, y]) => [x, y + 7]), "#6c747d", 2, 0.5],
      [upTo(g.warm), "#c2340c", 12],
      [from(Math.max(-20, g.warm - 90), g.hot), "#ff7d1c", 13],
      [from(g.warm, g.hot - 6), "#ffe3a0", 6],
    ]);
    many = 0;
    return { W, H, pad, base: metal(W, H, pad), over: `${open(W, H, pad)}${plates}${glows.join("")}${forks.join("")}${crack}</svg>` };
  }

  // a forged arrow: a blade that widens towards a barbed head, one face in the light and one in the shade
  function arrow(from, bend, to, width, metal) {
    const at = (t) => [0, 1].map((k) => (1 - t) * (1 - t) * from[k] + 2 * t * (1 - t) * bend[k] + t * t * to[k]);
    const far = Math.hypot(to[0] - from[0], to[1] - from[1]) + 1, head = Math.min(width * 3.1, far * 0.55), neck = 1 - head / far;
    const unit = (a, b) => { const x = b[0] - a[0], y = b[1] - a[1], n = Math.hypot(x, y) || 1; return [x / n, y / n]; };
    const off = (q, u, s, w) => [q[0] - u[1] * s * w, q[1] + u[0] * s * w];
    const poly = (pts) => "M" + pts.map((q) => q[0].toFixed(1) + " " + q[1].toFixed(1)).join("L") + "Z";
    const spine = Array.from({ length: 15 }, (_, i) => at((neck * i) / 14));
    const side = (s) => spine.map((q, i) => off(q, unit(at(Math.max(0, (neck * i) / 14 - 0.02)), at((neck * i) / 14 + 0.02)), s, width * (0.2 + 0.3 * (i / 14))));
    const end = spine[14], u = unit(end, to);
    const barb = (s) => { const q = off(end, u, s, width * 1.25); return [q[0] - u[0] * width * 0.7, q[1] - u[1] * width * 0.7]; };
    const face = (s) => poly([...spine, to, barb(s), ...side(s).reverse()]);
    const tones = { hot: ["#ffc56a", "#f0641a", "#fff1cf"], steel: ["#eaf1f4", "#7f97a5", "#ffffff"] }[metal];
    const all = poly([...side(-1), barb(-1), to, barb(1), ...side(1).reverse()]);
    return `<g style="filter: drop-shadow(0 5px 5px rgba(0,0,0,.75))"><path d="${all}" fill="#0b0c0e" stroke="#0b0c0e" stroke-width="7" stroke-linejoin="round"></path><path d="${face(-1)}" fill="${tones[0]}"></path><path d="${face(1)}" fill="${tones[1]}"></path><circle cx="${from[0]}" cy="${from[1]}" r="${width * 0.62}" fill="${tones[1]}" stroke="#0b0c0e" stroke-width="3"></circle><circle cx="${from[0]}" cy="${from[1]}" r="${width * 0.24}" fill="${tones[2]}"></circle></g>`;
  }

  // the slab of the menus: the same steel, with its crack and plates and the heat in it, from what the layout says:
  // `crack` (the line), `forks` (more cracks), `plates` ({pts, shade}), `warm`, `hot` and `white` (the parts of the
  // crack that burn, ever hotter), `glows` ({pts, w, o}: heat under the steel), `sparks` ([x, y, r, hot]); without
  // anything, plain steel. `part` draws only some of it, as pictures that lie over each other, in this order: "metal" is
  // the steel with its plates, "glow" the heat under the steel, "forks" the other cracks, "crack" the crack itself with
  // its sparks. All but the first are on nothing, so that those that belong to one crack can slide together
  function slab(s = {}) {
    const W = 1440, H = s.h ?? 900, pad = [0, 0];
    const only = s.part, has = (k) => !only || only === k;
    const base = has("metal") ? metal(W, H, pad) : null;
    if (!s.crack) return { W, H, pad, base };
    const plates = !has("metal") ? [] : (s.plates ?? []).map((p) => `<path d="${line(p.pts)}Z" fill="#000000" opacity="${p.shade}"></path>`).join("");
    const cut = s.cut ?? 18;
    // `warm`, `hot` and `white` are one line, or several apart
    const each = (x) => (!x?.length ? [] : Array.isArray(x[0][0]) ? x : [x]);
    const crack = [
      [s.crack, "#040405", cut],
      [s.crack.map(([x, y]) => [x, y + 7]), "#6c747d", 2, 0.5],
      ...each(s.warm).map((l) => [l, "#c2340c", 12]),
      ...each(s.hot).map((l) => [l, "#ff7d1c", 13]),
      ...each(s.white).map((l) => [l, "#ffe3a0", 6]),
    ];
    const sparks = !has("crack") ? "" : (s.sparks ?? []).map(([x, y, r, hot]) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${hot ? "#ffe3a0" : "#ff9d4d"}"></circle>`).join("");
    const glows = !has("glow") ? "" : (s.glows ?? []).map((g) => soft([[g.pts, "#ff5a14", g.w, g.o]])).join("");
    const forks = !has("forks") ? "" : (s.forks ?? []).map((f) => rough([[f, "#040405", cut]])).join("");
    const over = `${open(W, H, pad)}${plates}${glows}${forks}${has("crack") ? rough(crack) : ""}${sparks}</svg>`;
    many = 0;
    return { W, H, pad, base, over };
  }

  // the main button: a billet just out of the forge, `w` by `h`; it hugs its word, so it is sized to it (`fit`)
  function billet(w = 268, h = Math.round((w * 136) / 268)) {
    return `<svg width="${w}" height="${h}" viewBox="0 0 268 136" preserveAspectRatio="none" aria-hidden="true" style="position:absolute;left:0;top:0;overflow:visible">
<defs><linearGradient id="billet" x1="0" y1="0" x2="1" y2="0.35"><stop offset="0" stop-color="#ffdf8e"></stop><stop offset="0.45" stop-color="#ff9d33"></stop><stop offset="1" stop-color="#e2500f"></stop></linearGradient>
<filter id="billet-soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="9"/></filter>
<filter id="billet-rough" x="-10%" y="-10%" width="120%" height="120%"><feTurbulence type="fractalNoise" baseFrequency="0.035 0.05" numOctaves="3" seed="3" result="r"/><feDisplacementMap in="SourceGraphic" in2="r" scale="12" xChannelSelector="R" yChannelSelector="G"/></filter></defs>
<path d="M14 14L118 4 220 12 262 30 254 118 168 132 64 126 6 110Z" fill="#ff5a14" opacity="0.55" filter="url(#billet-soft)"></path>
<path d="M10 16L112 6 210 12 262 30 252 118 160 132 70 126 4 112Z" fill="url(#billet)" filter="url(#billet-rough)"></path></svg>`;
  }

  // how big a billet is for a word at a size: the word and a little heat around it
  let ruler = null;
  function fit(text, size) {
    ruler = ruler ?? document.createElement("canvas").getContext("2d");
    ruler.font = `800 ${size}px "Grenze Gotisch", Grenze, Georgia, serif`;
    const width = ruler.measureText(text).width;
    return { w: Math.round(width + size * 0.9), h: Math.round(size * 1.3) };
  }

  const eye = `<svg width="30" height="20" viewBox="0 0 30 20" class="eye"><path d="M2 10C7 3 23 3 28 10C23 17 7 17 2 10Z" stroke-width="2.4" stroke-linejoin="round"></path><circle cx="15" cy="10" r="4.2"></circle></svg>`;

  // the handle on the crack of the deck builder: a steel grip with an arrow, down to pull the results over the deck and up to push them back
  const handle = (pulled) => `<svg width="84" height="44" viewBox="0 0 84 44" class="handle" aria-hidden="true"><path class="grip" d="M6 12L16 5 68 4 79 13 76 33 66 40 17 40 5 31Z" stroke-width="4" stroke-linejoin="round"></path><path class="rim" d="M9 13L17 8 67 7 76 14" stroke-width="1.6"></path><path class="arrow" d="${pulled ? "M28 28L42 16 56 28" : "M28 16L42 28 56 16"}" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the crown on a card that may lead a Commander deck, a button's face; lit once the card leads
  const crown = (on) => `<svg width="44" height="44" viewBox="0 0 44 44" class="crown${on ? " on" : ""}" aria-hidden="true"><circle class="disc" cx="22" cy="22" r="15" stroke-width="2.5"></circle><path class="cr" d="M13 28L12 16 18 21 22 13 26 21 32 16 31 28Z" stroke-width="1.2" stroke-linejoin="round"></path></svg>`;

  // the hourglass on a card that is not yet ready, in the box of the card's mark
  const hourglass = `<svg viewBox="0 0 30 30" width="100%" height="100%" aria-hidden="true"><path d="M10 8h10M10 22h10M11 8c0 5 8 5 8 7s-8 2-8 7M19 8c0 5-8 5-8 7s8 2 8 7" fill="none" stroke="#d9d2c6" stroke-width="2" stroke-linecap="round"></path></svg>`;
  // the seal of an effect in the command zone, and the spark on a permanent that something is at work on
  const seal = `<svg viewBox="0 0 100 100" aria-hidden="true"><circle class="seal-disc" cx="50" cy="50" r="47"></circle><circle class="seal-ring" cx="50" cy="50" r="40"></circle><path class="seal-rays" d="M87.0 50.0L77.0 50.0M84.2 64.2L78.6 61.9M76.2 76.2L69.1 69.1M64.2 84.2L61.9 78.6M50.0 87.0L50.0 77.0M35.8 84.2L38.1 78.6M23.8 76.2L30.9 69.1M15.8 64.2L21.4 61.9M13.0 50.0L23.0 50.0M15.8 35.8L21.4 38.1M23.8 23.8L30.9 30.9M35.8 15.8L38.1 21.4M50.0 13.0L50.0 23.0M64.2 15.8L61.9 21.4M76.2 23.8L69.1 30.9M84.2 35.8L78.6 38.1"></path><path class="seal-star" d="M50 20Q53 47 80 50Q53 53 50 80Q47 53 20 50Q47 47 50 20Z"></path></svg>`;
  const spark = `<svg viewBox="0 0 30 30" width="100%" height="100%" aria-hidden="true"><path d="M15 4L18 12 26 15 18 18 15 26 12 18 4 15 12 12Z"></path></svg>`;

  // a plane, on its side with a swirl of its own, `size` wide: for the planes of a planar deck
  const planeIcon = (size) => `<svg class="plane-icon" width="${size}" height="${Math.round(size * 0.72)}" viewBox="0 0 64 46" aria-hidden="true"><rect x="2" y="2" width="60" height="42" rx="5" fill="none" stroke-width="3"></rect><path d="M32 12c9 0 14 7 11 13s-12 6-14 1 3-9 8-7" fill="none" stroke-width="3" stroke-linecap="round"></path></svg>`;

  // the tick that says a plane is in the deck, `size` square
  const tick = (size) => `<svg class="plane-tick-mark" width="${size}" height="${size}" viewBox="0 0 26 26" aria-hidden="true"><circle cx="13" cy="13" r="12"></circle><path d="M7 13.5l4 4 8-9" fill="none" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the magnifying glass of a search field, `size` square; `cls` and `style` are for the layout
  const glass = (size, cls = "", style = "") => `<svg${cls ? ` class="${cls}"` : ""} width="${size}" height="${size}" viewBox="0 0 34 34" aria-hidden="true"${style ? ` style="${style}"` : ""}><circle cx="14" cy="14" r="10" fill="none" stroke-width="3.5"></circle><path d="M22 22l9 9" stroke-width="4.5" stroke-linecap="round"></path></svg>`;

  // the ember that runs along the crack where the deck builder is lit; `style` is where it lies and how big it is
  const ember = (style) => `<svg class="dk-ember" viewBox="0 0 100 40" preserveAspectRatio="none" aria-hidden="true" style="${style}"><path d="M-3 31L12 24 20 29 36 13 45 19 58 7 69 15 84 4 103 10" fill="none" stroke="#ffc06a" stroke-width="2.4" stroke-linejoin="round" vector-effect="non-scaling-stroke"></path><path d="M36 13l-3 14 5 13M69 15l4 12-6 13" fill="none" stroke="#ff7d1c" stroke-width="1.8" stroke-linejoin="round" vector-effect="non-scaling-stroke"></path></svg>`;

  // the arrow that goes on in the deck builder and the draft; `style` is where it lies and which way it points
  const next = (style) => `<svg class="lm-arrow" width="44" height="28" viewBox="0 0 44 28" aria-hidden="true" style="${style}"><path d="M5 14H37M26 4L38 14 26 24" fill="none" stroke-width="5.5" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the mark in the deck builder that swaps piles for every card by itself (`apart` is what shows now): it draws the other
  const deckView = (apart) => {
    const box = ([x, y, h, w]) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="1.5"/>`;
    const piles = [[3, 3, 5, 14], [3, 10, 5, 14], [3, 17, 14, 14], [21, 3, 5, 14], [21, 10, 21, 14]];
    const each = [2, 14, 26].flatMap((x) => [[x, 3, 13, 9], [x, 19, 13, 9]]);
    return `<svg width="38" height="34" viewBox="0 0 38 34" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linejoin="round" aria-hidden="true">${(apart ? piles : each).map(box).join("")}</svg>`;
  };

  // the table in the settings, as a small picture: the crack with its heat
  const shape = () => `<svg width="100%" height="102" viewBox="0 0 100 102" preserveAspectRatio="none" aria-hidden="true" style="display:block"><path d="M0 58L18 54 34 57 52 50 70 52 86 46 100 45" fill="none" stroke="#040405" stroke-width="4" vector-effect="non-scaling-stroke"></path><path d="M0 58L18 54 34 57" fill="none" stroke="#ff7d1c" stroke-width="3" vector-effect="non-scaling-stroke"></path></svg>`;

  // the foil of a booster, by the code of its set (a grey one for none)
  function foil(code) {
    if (code == null) return "#3a3f45";
    let h = 7;
    for (const ch of code) h = (h * 31 + ch.charCodeAt(0)) % 360;
    return `hsl(${h} 30% 29%)`;
  }

  // a booster: crimped at both ends, in `foil`; its set's art is laid over its front by limited.js
  const PACK = "M4 0l6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 4 5V227l-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-4-5Z";
  const pack = (color) => `<svg width="100%" height="100%" viewBox="-5 0 150 232" preserveAspectRatio="none" aria-hidden="true"><path d="${PACK}" fill="${color}" stroke="#0b0c0e" stroke-width="3"></path><path d="M3 18H139M1 214H138" stroke="#000" stroke-opacity=".35" stroke-width="2"></path><path d="M14 0L44 0 18 232H4Z" fill="#fff" opacity=".16"></path><path d="M120 0H132L112 232H98Z" fill="#fff" opacity=".1"></path></svg>`;

  // a round picture of a player: the art of a card, with the ring that the skin draws round it
  const avatar = (size) => `<svg width="${size}" height="${size}" viewBox="0 0 100 100" aria-hidden="true"><circle cx="50" cy="50" r="46" fill="none" stroke="#0b0c0e" stroke-width="8"></circle><circle cx="50" cy="50" r="49" fill="none" stroke="#6b7078" stroke-width="2"></circle><path d="M14 72A42 42 0 0 0 66 91" fill="none" stroke="#ff7d1c" stroke-width="3" stroke-linecap="round"></path></svg>`;

  // the shape of the lines that part the screen, which the layout follows: where it sets words and cards along a line
  // it asks here. Anvil's are cracks: they run slanted and jag. `crack(c0, slope, span)` is the height at the left and
  // the slope of a line that is `slope` per pixel over `span` pixels (a level line is as high as it is at `at`, 0 to 1
  // of the way along, which is the middle if not said); `jag(v)` is how far a point wanders from the
  // course; `flat(points)` is a list of points on the line; `lean` is 1 for lines that slant, 0 for level ones
  // (skin.css has the same in --lean)
  const lines = { shape: "cracked", lean: 1, tilt: 1, crack: (c0, slope) => [c0, slope], jag: (v) => v, flat: (pts) => pts };


  // the planar die, a cube showing one of its sides on the right face: the walk, the chaos spiral, or blank
  const die = (side) => `<svg viewBox="0 0 56 56" aria-hidden="true"><path d="M28 5L51 17 28 29 5 17Z" fill="#3d4348" stroke="#ffe3a0" stroke-width="2.5" stroke-linejoin="round"></path><path d="M5 17L28 29V53L5 41Z" fill="#2b2f33" stroke="#ffe3a0" stroke-width="2.5" stroke-linejoin="round"></path><path d="M51 17L28 29V53L51 41Z" fill="#2b2f33" stroke="#ffe3a0" stroke-width="2.5" stroke-linejoin="round"></path>${side === "Chaos" ? '<path d="M39 36c-2-4-7-3-7 1s6 5 8 1" fill="none" stroke="#ff7d1c" stroke-width="2.4" stroke-linecap="round"></path>' : side === "Planeswalk" ? '<path d="M39 28L43 36 39 44 35 36Z" fill="none" stroke="#ffe3a0" stroke-width="2.2" stroke-linejoin="round"></path>' : '<circle cx="39.5" cy="36" r="2.4" fill="#ffe3a0"></circle>'}<circle cx="16" cy="32" r="2" fill="#ffe3a0"></circle><circle cx="28" cy="16.5" r="2" fill="#ffe3a0"></circle></svg>`;

  return { name: "anvil", lines, table, slab, arrow, billet, fit, eye, handle, deckView, crown, hourglass, seal, spark, planeIcon, tick, die, glass, ember, next, shape, foil, pack, avatar };
})();
