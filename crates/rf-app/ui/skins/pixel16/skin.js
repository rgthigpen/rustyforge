// 16-bit: a richer palette in ramps, one art pixel is 3 screen pixels, shading by dithering. The table is
// the stone floor of an old arena seen from above, with walls, torches, moss and a rug; the turn is a carpet runner
// with the step names on it and a brazier on the step it is in.
"use strict";

window.PIXEL = (() => {
  // ramps, dark to light
  const stone = ["#14161f", "#1b1e2a", "#222634", "#292e3e", "#343a4c", "#444c60", "#5c6478"];
  const wood = ["#2a1712", "#47271a", "#6b3d23", "#94602f", "#c08a48"];
  const moss = ["#14281e", "#1d3b28", "#2c5434", "#427343", "#679653"];
  const water = ["#0f2440", "#17406a", "#216a9a", "#38a0c4", "#86dce4"];
  const red = ["#2a0d14", "#47121c", "#701a26", "#a8282c", "#d84a34", "#f08048"];
  const gold = ["#5a3a10", "#8c6018", "#c49028", "#f0c04c", "#fce8a0"];
  const violet = ["#2a1a44", "#4c2c74", "#7c48ac", "#b478e0"];
  const skin = ["#8a5a48", "#bc8468", "#e8b890", "#fce0bc"];
  const grey = ["#000000", "#848ca0", "#aab2c4", "#cdd4e0", "#eef2f8", "#ffffff"];
  const c = { black: grey[0], white: grey[5] };

  function ground(P, rnd, { table }) {
    const S = 20;
    P.rect(0, 0, P.w, P.h, stone[0]);
    // flagstones in courses, each a tone of its own, lit at the top and left
    for (let j = 0, y = 0; y < P.h; j++, y += S) {
      for (let x = -(j % 2) * 13; x < P.w;) {
        const w = 22 + Math.floor(rnd() * 3) * 5;
        const tone = rnd() < 0.3 ? 2 : 1;
        P.rect(x + 1, y + 1, w - 1, S - 1, stone[tone]);
        P.rect(x + 1, y + 1, w - 2, 1, stone[tone + 1]);
        P.rect(x + 1, y + 1, 1, S - 2, stone[tone + 1]);
        // grit
        for (let n = 0; n < 7; n++) P.set(x + 2 + rnd() * (w - 4), y + 3 + rnd() * (S - 5), stone[tone + (rnd() < 0.5 ? 1 : -1)]);
        // a crack in some
        if (rnd() < 0.09 && table) {
          let cx = x + 3 + Math.floor(rnd() * (w - 8)), cy = y + 2;
          for (let k = 0; k < 14; k++) { P.set(cx, cy, stone[0]); P.set(cx + 1, cy, stone[tone + 1]); cy += 1; cx += Math.floor(rnd() * 3) - 1; }
        }
        x += w;
      }
    }
    // moss that creeps in from the sides and the corners
    const tuft = (x, y, r) => {
      for (let j = -r; j <= r; j++) for (let i = -r * 2; i <= r * 2; i++) {
        const d = (i * i) / 4 + j * j;
        if (d > r * r || rnd() < d / (r * r) * 0.8) continue;
        P.set(x + i, y + j, moss[rnd() < 0.2 ? 3 : rnd() < 0.5 ? 2 : 1]);
      }
    };
    for (let n = 0; table && n < 34; n++) { const left = rnd() < 0.5; tuft(Math.floor(left ? rnd() * 26 : P.w - rnd() * 26), Math.floor(rnd() * P.h), 2 + Math.floor(rnd() * 4)); }
    for (let n = 0; table && n < 6; n++) tuft(Math.floor(rnd() * P.w), Math.floor(rnd() * P.h), 2);
    // the walls of the arena
    if (table) rug(P);
    // walls of the arena at both sides, with pillars and torches
    const wall = (x0, mirror) => {
      P.rect(x0, 0, 7, P.h, stone[0]);
      for (let y = 0; y < P.h; y += 10) {
        P.rect(x0 + 1, y, 5, 9, stone[4]); P.rect(x0 + 1, y, 5, 1, stone[5]); P.rect(x0 + (mirror ? 1 : 5), y, 1, 9, stone[2]);
        P.set(x0 + 2 + Math.floor(rnd() * 3), y + 3 + Math.floor(rnd() * 4), moss[2]);
      }
      P.dither(mirror ? x0 - 3 : x0 + 7, 0, 3, P.h, stone[0]);
      for (const y of table ? [P.Y(186), P.Y(708)] : []) {
        P.rect(x0, y - 3, 7, 22, stone[0]); P.rect(x0 + 1, y - 2, 5, 3, stone[6]); P.rect(x0 + 1, y + 15, 5, 3, stone[5]);
        P.rect(x0 + 3, y + 6, 1, 9, wood[2]); P.rect(x0 + 2, y + 5, 3, 2, wood[3]);
        P.bmp(["..a..", ".aba.", ".bcb.", "abccb", ".bcb."], x0 + 1, y, { a: red[4], b: gold[2], c: gold[4] });
      }
    };
    wall(0, false);
    wall(P.w - 7, true);
  }

  // the rug under your side: a dark weave with a border
  function rug(P) {
    const rx = P.X(276), ry = P.Y(480), rw = P.n(888), rh = P.n(282);
    P.rect(rx - 1, ry - 1, rw + 2, rh + 2, stone[0]);
    P.rect(rx, ry, rw, rh, red[0]);
    P.dither(rx, ry, rw, rh, stone[1], 4);
    for (const [o, col] of [[1, wood[2]], [4, wood[1]]]) { P.rect(rx + o, ry + o, rw - 2 * o, 1, col); P.rect(rx + o, ry + rh - 1 - o, rw - 2 * o, 1, col); P.rect(rx + o, ry + o, 1, rh - 2 * o, col); P.rect(rx + rw - 1 - o, ry + o, 1, rh - 2 * o, col); }
    for (let x = rx + 8; x < rx + rw - 8; x += 8) { P.set(x, ry + 3, wood[3]); P.set(x, ry + rh - 4, wood[3]); }
    for (let y = ry + 2; y < ry + rh - 2; y += 3) { P.rect(rx - 4, y, 3, 1, wood[2]); P.rect(rx + rw + 1, y, 3, 1, wood[2]); }
  }

  // the runner: it lies from the line down to under the words; red up to now, bright where the turn is, plain ahead
  function turnLine(P, { y, warm, hot, w, menu }) {
    const top = y - 1, h = menu ? 5 : 21;
    P.dither(0, top + h, w, 2, stone[0]);
    for (const [x0, x1, face, weave, trim] of [[0, warm, red[1], red[0], gold[1]], [warm, hot, red[3], red[2], gold[3]], [hot, w, wood[0], stone[1], gold[0]]]) {
      if (x1 <= x0) continue;
      P.rect(x0, top, x1 - x0, h, face);
      for (let j = top + 2; j < top + h - 3; j += 2) for (let i = x0 + (j % 4 ? 2 : 0); i < x1; i += 6) P.set(i, j, weave);
      P.rect(x0, top, x1 - x0, 1, c.black); P.rect(x0, top + h - 1, x1 - x0, 1, c.black);
      P.rect(x0, top + 1, x1 - x0, 1, trim); P.rect(x0, top + h - 2, x1 - x0, 1, trim);
      if (!menu) for (let i = x0 + 2; i < x1; i += 4) { P.set(i, top + 2, trim); P.set(i, top + h - 3, trim); }
    }
    for (const x of [warm, hot]) { P.rect(x - 1, top, 3, h, c.black); P.rect(x, top + 1, 1, h - 2, gold[3]); }
    // a small flame in a bowl over the step the turn is in (the cards above leave 9 rows)
    const bx = Math.min(w - 12, hot - 9);
    P.bmp(["....r....", "...rgr...", "..rgygr..", "..gywyg..", "kkkkkkkkk", "klllllllk", ".kmmmmmk.", "..kkkkk..", "...kmk..."],
      bx, top - 8, { k: c.black, r: red[4], g: gold[2], y: gold[3], w: gold[4], l: stone[6], m: stone[5] });
  }

  function fork(P, cells, active) {
    for (const [x, y] of cells) {
      if (y < 0) continue;
      P.rect(x - 3, y, 6, 1, c.black);
      P.rect(x - 2, y, 4, 1, y % 7 < 1 ? stone[2] : active ? gold[2] : stone[4]);
      P.set(x - 2, y, active ? gold[4] : stone[5]);
    }
  }

  return {
    name: "pixel16", G: 3, sym: 13, emboss: true, thick: 4, thin: 0.22, colors: c, ground, turnLine, fork,
    black: c.black, white: c.white, night: stone[0], ink: grey[4], soft: grey[3], dim: grey[2], shade: stone[2], panel: stone[3], well: stone[0],
    accent: gold[3], red: red[3], blue: water[2], orange: red[4], spark: gold[4], active: gold[2],
    back: [wood[2], red[2]],
    button: [wood[2], wood[4], wood[1]],
    advance: (size) => (size >= 56 ? 30 : 23),
    arrows: { hot: red[4], steel: water[3] },
    looks: {
      usable: [water[4], "solid"], target: [red[4], "brackets"], attack: [red[5], "double", red[3]],
      block: [water[3], "double", water[2]], trigger: [violet[3], "dots"], pay: [gold[3], "dashed"],
    },
    pips: { W: skin[3], U: water[3], B: violet[3], R: red[4], G: moss[4], C: grey[2] },
    foils: [stone[4], water[1], moss[2], violet[1], wood[2], red[2]],
    all: [stone, wood, moss, water, red, gold, violet, skin, grey],
  };
})();
