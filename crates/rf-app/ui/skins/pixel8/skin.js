// 8-bit: twelve colours and black and white, one art pixel is 4 screen pixels. The table is black with
// stone bricks at the sides and a few stars; the turn is a ledge of blocks with a pennant on the step it is in.
"use strict";

window.PIXEL = (() => {
  const c = { black: "#000000", white: "#ffffff", night: "#181830", slate: "#40405c", gray: "#9c9cac", blue: "#2858d0", sky: "#68c8f8",
    red: "#d82838", orange: "#f08020", yellow: "#f8d848", green: "#38b048", forest: "#0c5c40", purple: "#a058d0", brown: "#804020" };

  // a brick, with its light top edge
  function brick(P, x, y, w, h, face, light) {
    P.rect(x, y, w, h, c.black);
    P.rect(x, y, w - 1, h - 1, face);
    P.rect(x, y, w - 1, 1, light);
  }

  function ground(P, rnd) {
    P.rect(0, 0, P.w, P.h, c.black);
    // a tiled floor, hardly there: a corner of each tile
    for (let y = 6; y < P.h; y += 12) for (let x = 8; x < P.w; x += 12) { P.set(x, y, c.night); P.set(x + 1, y, c.night); P.set(x, y + 1, c.night); }
    for (let n = 0; n < 70; n++) {
      const x = Math.floor(rnd() * P.w), y = Math.floor(rnd() * P.h), tone = rnd() < 0.2 ? c.gray : c.slate;
      P.set(x, y, tone);
      if (rnd() < 0.12) { P.set(x - 1, y, tone); P.set(x + 1, y, tone); P.set(x, y - 1, tone); P.set(x, y + 1, tone); }
    }
    // walls of brick at both sides
    for (let j = 0, y = 0; y < P.h; j++, y += 4) {
      const off = j % 2 ? 4 : 0;
      for (let x = -off; x < 4; x += 8) brick(P, x, y, 8, 4, c.night, c.slate);
      for (let x = P.w - 4 - off; x < P.w; x += 8) brick(P, x, y, 8, 4, c.night, c.slate);
      P.rect(4, y, 4 - off + 0, 4, off ? c.black : c.black);
      P.rect(P.w - 8, y, 4, 4, c.black);
      if (j % 2) { brick(P, 0, y, 4, 4, c.night, c.slate); brick(P, P.w - 4, y, 4, 4, c.night, c.slate); }
    }
    P.rect(4, 0, 1, P.h, c.black); P.rect(P.w - 5, 0, 1, P.h, c.black);
  }

  // the ledge: blocks, lit up to the step the turn is in; a pennant stands on that step
  function turnLine(P, { y, warm, hot, w, menu }) {
    const size = 6, top = y - 4;
    for (let x = 0; x < w; x += size) {
      const mid = x + size / 2;
      const now = mid >= warm && mid < hot, done = mid < warm;
      const [face, light] = now ? [c.yellow, c.white] : done ? [c.brown, c.orange] : [c.night, c.slate];
      brick(P, x, top, size, 4, face, light);
      P.rect(x, top + 4, size - 1, 1, now ? c.orange : c.black);
    }
    if (menu) return;
    // a marker over the step the turn is in: a little wedge that points down at it (the cards above leave 4 rows)
    const px = Math.min(w - 12, hot - 8);
    P.bmp(["kkkkkkkkk", "kwrrrrrrk", ".krrrrrk.", "..krrrk..", "...krk...", "....k...."], px - 4, top - 5, { k: c.black, r: c.red, w: c.white });
  }

  // the fork between two opponents: a post of blocks
  function fork(P, cells, active) {
    cells.forEach(([x, y], k) => {
      if (y < 0 || k % 4) return;
      brick(P, x - 1, y - 3, 3, 4, active ? c.yellow : c.night, active ? c.white : c.slate);
    });
  }

  return {
    name: "pixel8", G: 4, sym: 9, emboss: false, thick: 4, thin: 0.2, colors: c, ground, turnLine, fork,
    black: c.black, white: c.white, night: c.night, ink: c.white, soft: c.gray, dim: c.gray, shade: c.slate, panel: c.night, well: c.black,
    accent: c.yellow, red: c.red, blue: c.blue, orange: c.orange, spark: c.orange, active: c.orange,
    back: [c.brown, c.red],
    button: [c.red, c.orange, c.brown],
    // Press Start 2P is one width; the style file sets the buttons at 24
    advance: () => 24,
    arrows: { hot: c.red, steel: c.sky },
    looks: {
      usable: [c.sky, "solid"], target: [c.red, "brackets"], attack: [c.orange, "double", c.red],
      block: [c.blue, "solid"], trigger: [c.purple, "dots"], pay: [c.yellow, "dashed"],
    },
    pips: { W: c.white, U: c.sky, B: c.gray, R: c.red, G: c.green, C: c.gray },
    foils: [c.slate, c.blue, c.forest, c.purple, c.brown, c.red],
  };
})();
