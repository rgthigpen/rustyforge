// The card that the mouse is on, anywhere in the app: a copy of it lies on top of everything, a little bigger, upright
// and ringed, so that it is plain which card is meant. The card itself stays where it is and goes on taking the mouse, so
// moving along a pile steps from card to card and clicks land as they always did.
"use strict";

window.Raise = (() => {
  // it grows to twice its size, but no wider than this, and by this many pixels at least (big cards)
  const WIDEST = 360, LEAST = 14, READ = 300;
  const W = 1440, H = 900;
  const stage = document.getElementById("stage");
  const top = document.createElement("div");
  top.id = "raised";
  top.setAttribute("aria-hidden", "true");
  let mouse = null;
  let on = null;
  // which card the copy on top is of, so that a redraw under a mouse that stands still does not make it grow again
  let who = null;
  const identity = (card) => card.dataset.id ?? card.dataset.k ?? card.getAttribute("aria-label");

  // how a card of this size at this place (its middle, in the stage) is shown: how many times as big, and its middle,
  // moved so that all of it is in the window; `tapped` ones lie on their side. Only arithmetic (ui/raise.test.js)
  // An effect is made `wide` enough to be read
  function place(x, y, w, h, tapped, edge = 8, wide = 0) {
    const scale = Math.max(wide, w + LEAST, Math.min(2 * w, WIDEST)) / w;
    const [bw, bh] = tapped ? [h * scale, w * scale] : [w * scale, h * scale];
    const keep = (at, size, all) => (size + 2 * edge > all ? all / 2 : Math.min(all - edge - size / 2, Math.max(edge + size / 2, at)));
    return { scale, x: keep(x, bw, W), y: keep(y, bh, H) };
  }

  // `soft`: the mouse left to nothing, so the copy shrinks back to the card (it does not hold anything up)
  function lower(soft) {
    on = null;
    const c = top.firstChild;
    if (soft && c && c.sink && window.Motion?.go(c, [{ transform: c.style.transform }, { transform: c.sink }], 90, { kind: "raise", done: () => { if (top.firstChild === c && !on) { top.remove(); who = null; } } })) return;
    who = null;
    top.remove();
  }

  function raise(card) {
    // measured as if its animations were over: a card that is sliding to its place is raised there
    const r = window.Motion ? window.Motion.settled(card, () => card.getBoundingClientRect()) : card.getBoundingClientRect(), s = stage.getBoundingClientRect();
    const k = stage.offsetWidth ? s.width / stage.offsetWidth : 1;
    const w = card.offsetWidth, h = card.offsetHeight;
    if (!w || !r.width) { lower(); return; }
    const turn = +(/rotate\((-?[\d.]+)deg\)/.exec(card.style.transform)?.[1] ?? 0);
    const tapped = Math.abs(turn) > 45;
    const wide = card.drawn && w < READ ? READ : 0;
    const at = place((r.left + r.width / 2 - s.left) / k, (r.top + r.height / 2 - s.top) / k, w, h, tapped, 8, wide);
    const copy = card.cloneNode(true);
    copy.removeAttribute("title");
    copy.removeAttribute("data-id");
    Object.assign(copy.style, { left: at.x - w / 2 + "px", top: at.y - h / 2 + "px", transform: `rotate(${tapped ? 90 : 0}deg) scale(${at.scale})`, zIndex: "", opacity: "", transition: "none" });
    // it grows from where the card is, its size and its tilt; stepping on to another card only the new one grows
    const key = identity(card);
    // drawn in that size instead of stretched, as there is more on it then
    if (wide) {
      copy.replaceChildren(card.drawn(wide));
      const tall = Math.round((wide * h) / w);
      Object.assign(copy.style, { width: wide + "px", height: tall + "px", left: at.x - wide / 2 + "px", top: at.y - tall / 2 + "px", translate: "", transform: "rotate(0deg) scale(1)" });
    }
    const sink = `translate(${(r.left + r.width / 2 - s.left) / k - at.x}px, ${(r.top + r.height / 2 - s.top) / k - at.y}px) rotate(${turn}deg) scale(${wide ? w / wide : 1})`;
    const grow = key !== who || !top.firstChild;
    const final = copy.style.transform;
    copy.sink = sink;
    top.replaceChildren(copy);
    if (top.parentNode !== stage) stage.append(top);
    if (grow) window.Motion?.go(copy, [{ transform: sink }, { transform: "translate(0px, 0px) " + final }], 110, { kind: "raise" });
    who = key;
    on = card;
  }

  // the card under the mouse, if there is one and nothing is being dragged
  function look(again) {
    const hit = mouse && !mouse.down ? document.elementFromPoint(mouse.x, mouse.y)?.closest(".card") : null;
    if (!hit || !stage.contains(hit) || hit.closest(".closeup")) { if (on) lower(true); return; }
    // the card whose ways to act are open is not enlarged over them
    if (hit.classList.contains("look-target") && stage.querySelector(".ways")) { if (on) lower(); return; }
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
      // not what the page does with its own copies: the raised one and those that fly (motion.js)
      const own = (n) => n === top || n.id === "fly" || n.classList?.contains("flying");
      if (mouse && all.some((m) => !m.target.closest?.("#raised, #fly") && ![...m.addedNodes, ...m.removedNodes].some(own))) look(true);
    }).observe(stage, { childList: true, subtree: true });
  }

  return { start, place };
})();
if (typeof document.addEventListener === "function") window.Raise.start();
