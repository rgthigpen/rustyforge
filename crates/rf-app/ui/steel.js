// The steel under everything, as a picture. The skin draws it as SVG with filters (hammered, scratched, rough), which
// takes the web view a third of a second and more each time it is put in the page or anything over it changes. So each
// drawing is made once, into a canvas that the web view keeps as a layer of its own, and that is put in again.
"use strict";

window.Steel = (() => {
  // how many drawings of cracks are kept: the steps of a turn come round again
  const KEEP = 5;
  const kept = new Map();
  // the last crack of each kind, shown until the next one is drawn
  const last = {};

  const ratio = () => Math.min(3, (window.devicePixelRatio || 1) * Math.min(window.innerWidth / 1440, window.innerHeight / 900) || 1);

  // draws an SVG into a canvas as sharp as the window shows it; `done` once it is there
  function render(canvas, svg, w, h) {
    const r = ratio();
    const img = new Image();
    img.src = "data:image/svg+xml," + encodeURIComponent(svg);
    return img.decode().then(() => {
      canvas.width = Math.round(w * r);
      canvas.height = Math.round(h * r);
      canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
      canvas.ratio = r;
    });
  }

  function fresh() {
    const c = document.createElement("canvas");
    c.width = c.height = 1;
    return c;
  }

  // the canvas of a drawing, from those that are kept if it is as sharp as it should be
  function picture(svg, w, h) {
    let k = kept.get(svg);
    if (!k || (k.canvas.ratio && Math.abs(k.canvas.ratio / ratio() - 1) > 0.1)) {
      const canvas = k?.canvas ?? fresh();
      k = { canvas, ready: false };
      k.done = render(canvas, svg, w, h).then(() => { k.ready = true; }).catch((e) => console.error("steel", e));
    }
    kept.delete(svg);
    kept.set(svg, k);
    // the plain steel stays: it is under every screen
    for (const [key] of kept) {
      if (kept.size <= KEEP + 1) break;
      if (key !== svg && !key.includes("hammered")) kept.delete(key);
    }
    return k;
  }

  // the same canvas, or a copy if it is in the page already
  function place(box, k) {
    let c = k.canvas;
    if (c.isConnected) {
      c = fresh();
      const copy = () => { c.width = k.canvas.width; c.height = k.canvas.height; c.getContext("2d").drawImage(k.canvas, 0, 0); };
      if (k.ready) copy(); else k.done.then(copy);
    }
    box.append(c);
    return c;
  }

  // an element with the steel that the skin drew: `base` the metal, `over` its cracks, plates and heat (if any). With
  // `kind`, the crack of that kind that was shown before stays until the new one is drawn.
  function steel(d, kind) {
    const [px, py] = d.pad ?? [0, 0];
    const w = d.W + 2 * px, h = d.H + 2 * py;
    const box = document.createElement("div");
    box.className = "steel";
    Object.assign(box.style, { width: d.W + "px", height: d.H + "px" });
    // a skin that draws its own canvases (pixel art) puts them in the box itself
    if (d.paint) { d.paint(box); return box; }
    const at = (c) => Object.assign(c.style, { left: -px + "px", top: -py + "px", width: w + "px", height: h + "px" });
    if (d.base) at(place(box, picture(d.base, w, h)));
    if (d.over) {
      const k = picture(d.over, w, h);
      const before = kind ? last[kind] : null;
      if (!k.ready && before?.ready && before.canvas.width > 1) {
        const old = place(box, before);
        at(old);
        k.done.then(() => { if (box.contains(old)) { at(place(box, k)); old.remove(); } });
      } else at(place(box, k));
      if (kind) last[kind] = k;
    }
    return box;
  }

  return steel;
})();
