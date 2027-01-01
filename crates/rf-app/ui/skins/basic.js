// The bare skins, Basic dark and Basic light: how the table, the turn line, arrows and the main button are drawn
// (basic.css has the look, each skin's skin.css the colours). The table is one flat colour, the turn line one straight thin rule, and nothing has a
// glow, a texture or a filter.
"use strict";

window.Skin = (() => {
  const line = (pts) => "M" + pts.map((q) => Math.round(q[0]) + " " + Math.round(q[1])).join("L");
  // the drawn table is made into a picture, which cannot see the page's variables: they are read here
  const css = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const stroke = (pts, color, w) => `<path d="${line(pts)}" stroke="${color}" stroke-width="${w}" fill="none"></path>`;
  const open = (W, H, [px, py]) =>
    `<svg xmlns="http://www.w3.org/2000/svg" width="${W + 2 * px}" height="${H + 2 * py}" viewBox="${-px} ${-py} ${W + 2 * px} ${H + 2 * py}">`;
  const flat = (W, H, pad) => `${open(W, H, pad)}<rect x="${-pad[0]}" y="${-pad[1]}" width="${W + 2 * pad[0]}" height="${H + 2 * pad[1]}" fill="${css("--table")}"></rect></svg>`;

  // the table: thin rules between the opponents, the turn line, and a solid bar on it over the step the turn is in
  function table(g) {
    const W = g.W, H = g.H;
    const pad = g.fill || [0, 0];
    if (pad[0]) {
      const first = g.crack[0], end = g.crack[g.crack.length - 1];
      g.crack = [[first[0] - pad[0], first[1]], ...g.crack, [end[0] + pad[0], end[1]]];
    }
    const ink = css("--ink"), rule = css("--rule"), y = (x) => g.crackY(x);
    const forks = g.forks.map((f) => stroke(f.pts, rule, 1) + (f.active ? stroke(f.pts, ink, 3) : "")).join("");
    const bar = stroke([[g.warm, y(g.warm) - 1], [g.hot, y(g.hot) - 1]], ink, 8);
    return { W, H, pad, base: flat(W, H, pad), over: `${open(W, H, pad)}${forks}${stroke(g.crack, rule, 1.5)}${bar}</svg>` };
  }

  // a straight line with a plain head: solid for what attacks and what is cast, dashed for blocks. A thin edge of the
  // table's colour keeps it apart from the cards under it
  function arrow(from, bend, to, width, kind) {
    const dx = to[0] - from[0], dy = to[1] - from[1], far = Math.hypot(dx, dy) || 1, ux = dx / far, uy = dy / far;
    const w = Math.max(3, width * 0.45), head = Math.min(w * 4, far * 0.55);
    const end = [to[0] - ux * head, to[1] - uy * head];
    const corner = (s) => `${(end[0] - uy * s * head * 0.5).toFixed(1)} ${(end[1] + ux * s * head * 0.5).toFixed(1)}`;
    const d = `M${from[0].toFixed(1)} ${from[1].toFixed(1)}L${end[0].toFixed(1)} ${end[1].toFixed(1)}`;
    const tip = `M${corner(-1)}L${to[0].toFixed(1)} ${to[1].toFixed(1)}L${corner(1)}Z`;
    const color = kind === "steel" ? "var(--block)" : "var(--attack)";
    const dash = kind === "steel" ? ` stroke-dasharray="${w * 2.4} ${w * 1.4}"` : "";
    return `<g><path d="${d}" style="stroke:var(--table)" stroke-width="${w + 4}" fill="none"></path><path d="${tip}" style="stroke:var(--table);fill:var(--table)" stroke-width="4"></path>`
      + `<path d="${d}" style="stroke:${color}" stroke-width="${w}" fill="none"${dash}></path><path d="${tip}" style="fill:${color}"></path>`
      + `<circle cx="${from[0]}" cy="${from[1]}" r="${w}" style="fill:${color};stroke:var(--table)" stroke-width="2"></circle></g>`;
  }

  // the menus: the flat colour, the lines the layout asks for, and the part of one that is chosen drawn heavier
  function slab(s = {}) {
    const W = 1440, H = s.h ?? 900, pad = [0, 0];
    const only = s.part, has = (k) => !only || only === k;
    const base = has("metal") ? flat(W, H, pad) : null;
    if (!s.crack) return { W, H, pad, base };
    const rule = css("--rule"), ink = css("--ink");
    const forks = !has("forks") ? "" : (s.forks ?? []).map((f) => stroke(f, rule, 1)).join("");
    // heavy only where it marks something: the pieces apart under the words that are chosen (the settings). One piece
    // of heat from the edge is only heat, and is not drawn
    const marks = Array.isArray(s.hot?.[0]?.[0]) ? s.hot : [];
    const main = !has("crack") ? "" : stroke(s.crack, rule, 1.5) + marks.map((l) => stroke(l, ink, 4)).join("");
    return { W, H, pad, base, over: `${open(W, H, pad)}${forks}${main}</svg>` };
  }

  // the main button: a solid rectangle
  // the block is drawn a little inside its box, so that what stands right under the button stays clear of it
  const billet = (w = 268, h = Math.round((w * 136) / 268)) =>
    `<svg width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" aria-hidden="true" style="position:absolute;left:0;top:0"><rect y="${Math.round(h * 0.06)}" width="${w}" height="${h - 2 * Math.round(h * 0.06)}" style="fill:var(--ink)"></rect></svg>`;

  // the font is asked for at once, so that the first button is measured with it
  globalThis.document?.fonts?.load("700 40px Basic")?.catch?.(() => {});

  let ruler = null;
  function fit(text, size) {
    ruler = ruler ?? document.createElement("canvas").getContext("2d");
    ruler.font = `700 ${size}px Basic, "Segoe UI", Arial, sans-serif`;
    return { w: Math.round(ruler.measureText(text).width + size * 1.1), h: Math.round(size * 1.34) };
  }

  const eye = `<svg width="30" height="20" viewBox="0 0 30 20" class="eye"><path d="M2 10C7 3 23 3 28 10C23 17 7 17 2 10Z" stroke-width="2"></path><circle cx="15" cy="10" r="4.2"></circle></svg>`;
  const handle = (pulled) => `<svg width="84" height="44" viewBox="0 0 84 44" class="handle" aria-hidden="true"><path class="grip" d="M4 6H80V38H4Z" stroke-width="1.5"></path><path class="arrow" d="${pulled ? "M30 28L42 16 54 28" : "M30 16L42 28 54 16"}" stroke-width="3"></path></svg>`;
  const crown = (on) => `<svg width="44" height="44" viewBox="0 0 44 44" class="crown${on ? " on" : ""}" aria-hidden="true"><circle class="disc" cx="22" cy="22" r="15" stroke-width="1.5"></circle><path class="cr" d="M13 28L12 16 18 21 22 13 26 21 32 16 31 28Z"></path></svg>`;
  const hourglass = `<svg viewBox="0 0 30 30" width="100%" height="100%" aria-hidden="true"><path d="M10 8h10M10 22h10M11 8c0 5 8 5 8 7s-8 2-8 7M19 8c0 5-8 5-8 7s8 2 8 7" fill="none" style="stroke:var(--ink)" stroke-width="2"></path></svg>`;
  // the seal of an effect in the command zone, and the spark on a permanent that something is at work on
  const seal = `<svg viewBox="0 0 100 100" aria-hidden="true"><circle class="seal-disc" cx="50" cy="50" r="47"></circle><circle class="seal-ring" cx="50" cy="50" r="40"></circle><path class="seal-rays" d="M87.0 50.0L77.0 50.0M84.2 64.2L78.6 61.9M76.2 76.2L69.1 69.1M64.2 84.2L61.9 78.6M50.0 87.0L50.0 77.0M35.8 84.2L38.1 78.6M23.8 76.2L30.9 69.1M15.8 64.2L21.4 61.9M13.0 50.0L23.0 50.0M15.8 35.8L21.4 38.1M23.8 23.8L30.9 30.9M35.8 15.8L38.1 21.4M50.0 13.0L50.0 23.0M64.2 15.8L61.9 21.4M76.2 23.8L69.1 30.9M84.2 35.8L78.6 38.1"></path><path class="seal-star" d="M50 20Q53 47 80 50Q53 53 50 80Q47 53 20 50Q47 47 50 20Z"></path></svg>`;
  const spark = `<svg viewBox="0 0 30 30" width="100%" height="100%" aria-hidden="true"><path d="M15 4L18 12 26 15 18 18 15 26 12 18 4 15 12 12Z"></path></svg>`;
  // the mark in the deck builder that swaps piles for every card by itself (`apart` is what shows now): it draws the other
  const deckView = (apart) => {
    const box = ([x, y, h, w]) => `<rect x="${x}" y="${y}" width="${w}" height="${h}"/>`;
    const piles = [[3, 3, 5, 14], [3, 10, 5, 14], [3, 17, 14, 14], [21, 3, 5, 14], [21, 10, 21, 14]];
    const each = [2, 14, 26].flatMap((x) => [[x, 3, 13, 9], [x, 19, 13, 9]]);
    return `<svg width="38" height="34" viewBox="0 0 38 34" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">${(apart ? piles : each).map(box).join("")}</svg>`;
  };
  // a plane, on its side with a swirl of its own, `size` wide: for the planes of a planar deck
  const planeIcon = (size) => `<svg class="plane-icon" width="${size}" height="${Math.round(size * 0.72)}" viewBox="0 0 64 46" aria-hidden="true"><rect x="2" y="2" width="60" height="42" rx="5" fill="none" stroke-width="3"></rect><path d="M32 12c9 0 14 7 11 13s-12 6-14 1 3-9 8-7" fill="none" stroke-width="3" stroke-linecap="round"></path></svg>`;

  // the tick that says a plane is in the deck, `size` square
  const tick = (size) => `<svg class="plane-tick-mark" width="${size}" height="${size}" viewBox="0 0 26 26" aria-hidden="true"><circle cx="13" cy="13" r="12"></circle><path d="M7 13.5l4 4 8-9" fill="none" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

  // the magnifying glass of a search field, `size` square; `cls` and `style` are for the layout
  const lens = (size, cls = "", style = "") => `<svg${cls ? ` class="${cls}"` : ""} width="${size}" height="${size}" viewBox="0 0 34 34" aria-hidden="true"${style ? ` style="${style}"` : ""}><circle cx="14" cy="14" r="10" fill="none" stroke-width="3"></circle><path d="M22 22l9 9" stroke-width="4" stroke-linecap="round"></path></svg>`;

  // no light runs along the lines here
  const ember = () => `<svg class="dk-ember" width="0" height="0" aria-hidden="true"></svg>`;
  const next = (style) => `<svg class="lm-arrow" width="44" height="28" viewBox="0 0 44 28" aria-hidden="true" style="${style}"><path d="M5 14H37M26 4L38 14 26 24" fill="none" stroke-width="3"></path></svg>`;
  const shape = () => `<svg width="100%" height="102" viewBox="0 0 100 102" preserveAspectRatio="none" aria-hidden="true" style="display:block"><path d="M0 52H100" fill="none" style="stroke:var(--rule)" stroke-width="1.5" vector-effect="non-scaling-stroke"></path><path d="M0 52H34" fill="none" style="stroke:var(--ink)" stroke-width="5" vector-effect="non-scaling-stroke"></path></svg>`;

  // a booster: a flat wrapper in the colour of its set, crimped at both ends
  function foil(code) {
    if (code == null) return "#3a433d";
    let h = 7;
    for (const ch of code) h = (h * 31 + ch.charCodeAt(0)) % 360;
    return `hsl(${h} 28% 28%)`;
  }
  const PACK = "M4 0l6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 6 5 6-5 4 5V227l-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-6-5-6 5-4-5Z";
  const pack = (color) => `<svg width="100%" height="100%" viewBox="-5 0 150 232" preserveAspectRatio="none" aria-hidden="true"><path d="${PACK}" fill="${color}" style="stroke:var(--card-edge)" stroke-width="2"></path><path d="M3 18H139M1 214H138" stroke="#fff" stroke-opacity=".3" stroke-width="1"></path></svg>`;
  const avatar = (size) => `<svg width="${size}" height="${size}" viewBox="0 0 100 100" aria-hidden="true"><circle cx="50" cy="50" r="47" fill="none" style="stroke:var(--ink)" stroke-width="2.5"></circle></svg>`;

  // the lines that part the screen are straight and level
  // cards lie straight (`tilt`); the names of the steps lie over the arrows that cross them (`stepsOnTop`)
  const lines = {
    shape: "straight", lean: 0, tilt: 0, stepsOnTop: true,
    crack: (c0, slope, span, at = 0.5) => [c0 - slope * span * at, 0],
    jag: () => 0,
    flat: (pts) => { const y = pts.reduce((n, q) => n + q[1], 0) / pts.length; return pts.map(([x]) => [x, y]); },
  };

  // the planar die: a flat cube
  const die = (side) => `<svg viewBox="0 0 56 56" aria-hidden="true"><path d="M28 5L51 17 28 29 5 17Z" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linejoin="round"></path><path d="M5 17L28 29V53L5 41Z" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linejoin="round"></path><path d="M51 17L28 29V53L51 41Z" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linejoin="round"></path>${side === "Chaos" ? '<path d="M39 36c-2-4-7-3-7 1s6 5 8 1" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"></path>' : side === "Planeswalk" ? '<path d="M39 28L43 36 39 44 35 36Z" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round"></path>' : '<circle cx="39.5" cy="36" r="2.4" fill="currentColor"></circle>'}<circle cx="16" cy="32" r="2" fill="currentColor"></circle><circle cx="28" cy="16.5" r="2" fill="currentColor"></circle></svg>`;

  return { name: "basic", lines, table, slab, arrow, billet, fit, eye, handle, deckView, crown, hourglass, seal, spark, planeIcon, tick, die, glass: lens, ember, next, shape, foil, pack, avatar };
})();
