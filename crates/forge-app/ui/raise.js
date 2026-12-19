// The card that the mouse is on, anywhere in the app: a copy of it lies on top of everything, a little bigger, upright
// and ringed, so that it is plain which card is meant. The card itself stays where it is and goes on taking the mouse, so
// moving along a pile steps from card to card and clicks land as they always did.
"use strict";

window.Raise = (() => {
  // how much it grows, and by how many pixels at least (small cards) and at most (big ones)
  const GROW = 0.15, LEAST = 14, MOST = 30;
  const W = 1440, H = 900;
  const stage = document.getElementById("stage");
  const top = document.createElement("div");
  top.id = "raised";
  top.setAttribute("aria-hidden", "true");
  let mouse = null;
  let on = null;

  // how a card of this size at this place (its middle, in the stage) is shown: how many times as big, and its middle,
  // moved so that all of it is in the window; `tapped` ones lie on their side. Only arithmetic (ui/raise.test.js)
  function place(x, y, w, h, tapped, edge = 8) {
    const scale = (w + Math.min(MOST, Math.max(LEAST, w * GROW))) / w;
    const [bw, bh] = tapped ? [h * scale, w * scale] : [w * scale, h * scale];
    const keep = (at, size, all) => (size + 2 * edge > all ? all / 2 : Math.min(all - edge - size / 2, Math.max(edge + size / 2, at)));
    return { scale, x: keep(x, bw, W), y: keep(y, bh, H) };
  }

  function lower() {
    on = null;
    top.remove();
  }

  function raise(card) {
    const r = card.getBoundingClientRect(), s = stage.getBoundingClientRect();
    const k = stage.offsetWidth ? s.width / stage.offsetWidth : 1;
    const w = card.offsetWidth, h = card.offsetHeight;
    if (!w || !r.width) { lower(); return; }
    const turn = +(/rotate\((-?[\d.]+)deg\)/.exec(card.style.transform)?.[1] ?? 0);
    const tapped = Math.abs(turn) > 45;
    const at = place((r.left + r.width / 2 - s.left) / k, (r.top + r.height / 2 - s.top) / k, w, h, tapped);
    const copy = card.cloneNode(true);
    copy.removeAttribute("title");
    copy.removeAttribute("data-id");
    Object.assign(copy.style, { left: at.x - w / 2 + "px", top: at.y - h / 2 + "px", transform: `rotate(${tapped ? 90 : 0}deg) scale(${at.scale})`, zIndex: "", opacity: "", transition: "none" });
    top.replaceChildren(copy);
    if (top.parentNode !== stage) stage.append(top);
    on = card;
  }

  // the card under the mouse, if there is one and nothing is being dragged
  function look(again) {
    const hit = mouse && !mouse.down ? document.elementFromPoint(mouse.x, mouse.y)?.closest(".card") : null;
    if (!hit || !stage.contains(hit)) { if (on) lower(); return; }
    if (hit !== on || again) raise(hit);
  }

  function start() {
    const moved = (e) => {
      if (e.pointerType === "touch") return;
      mouse = { x: e.clientX, y: e.clientY, down: e.buttons !== 0 };
      look(false);
    };
    for (const kind of ["pointermove", "pointerdown", "pointerup"]) window.addEventListener(kind, moved, true);
    document.documentElement.addEventListener("pointerleave", () => { mouse = null; look(false); });
    // nothing is raised while cards run by under the mouse
    let still = 0;
    window.addEventListener("scroll", () => {
      if (on) lower();
      clearTimeout(still);
      still = setTimeout(() => look(true), 120);
    }, true);
    // the screen was drawn again under a mouse that stands still
    new MutationObserver((all) => {
      if (mouse && all.some((m) => m.target !== top && ![...m.addedNodes, ...m.removedNodes].includes(top))) look(true);
    }).observe(stage, { childList: true, subtree: true });
  }

  return { start, place };
})();
if (typeof document.addEventListener === "function") window.Raise.start();
