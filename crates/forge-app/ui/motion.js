// The small animations of the app, and the one place that says whether there are any. They only LOOK like things came
// from elsewhere: state, DOM and clicks are already at their final places when an animation starts, so nothing waits for
// one and a click in the middle of one lands on the final state. Only transform and opacity are animated, with the Web
// Animations API, and what is done leaves nothing behind. Reduced motion and the setting "moves: at once" mean none.
"use strict";

window.Motion = (() => {
  // how long the setting makes a thing last, as a multiple of the normal time
  const SPEED = { "at once": 0, quick: 1, slow: 2.5 };
  const EASE = "cubic-bezier(.2,.8,.2,1)";
  // more cards than this on the move at once, and the redraw is not animated: it would only be a smear
  const MANY = 40;

  // Pure parts (ui/motion.test.js)

  const factor = (setting, reduced) => (reduced ? 0 : SPEED[setting] ?? 1);
  const span = (ms, f) => Math.round(ms * f);

  // how far a card came, from where it was drawn (`a`) to where it is (`b`): both {x, y, w, h, turn} with the top left
  // before turning, as the page draws cards. null if it did not move
  function shift(a, b) {
    const dx = a.x + a.w / 2 - (b.x + b.w / 2), dy = a.y + a.h / 2 - (b.y + b.h / 2);
    // the small tilts that cards are laid down with change with the order they are drawn in: only a card that is tapped
    // or untapped turns
    const turns = Math.abs(a.turn - b.turn) > 30;
    if (Math.abs(dx) < 1.5 && Math.abs(dy) < 1.5 && !turns) return null;
    return { dx, dy, from: turns ? a.turn : b.turn, to: b.turn };
  }

  // what the cards do between two drawings (Maps of key to place): those in both that moved, those that came, those
  // that went. null if it is too much to follow
  function plan(before, after, most = MANY) {
    const moved = [], came = [], gone = [];
    for (const [k, b] of after) {
      const a = before.get(k);
      if (!a) { came.push(k); continue; }
      const s = shift(a, b);
      if (s) moved.push([k, s]);
    }
    for (const k of before.keys()) if (!after.has(k)) gone.push(k);
    return moved.length + came.length + gone.length > most ? null : { moved, came, gone };
  }

  // the transform of a card that is at `s` away from where it is: it starts there and comes
  const from = (s) => `translate(${s.dx}px, ${s.dy}px) rotate(${s.from}deg)` + (s.k ? ` scale(${s.k})` : "");
  const to = (s) => `translate(0px, 0px) rotate(${s.to}deg)` + (s.k ? " scale(1)" : "");

  // the turn in degrees of what `style.transform` says (rotate only)
  const turnOf = (t) => +(/rotate\((-?[\d.]+)deg\)/.exec(t ?? "")?.[1] ?? 0);

  // Browser parts

  const root = typeof document !== "undefined" && document.documentElement ? document : null;
  const reduced = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : { matches: false };
  let setting = "quick";
  const now = () => factor(setting, reduced.matches);
  const on = () => now() > 0;
  const ms = (n) => span(n, now());

  // the setting of moves, set whenever the settings change
  function use(s) {
    setting = s ?? "quick";
    if (root?.body) root.body.style.setProperty("--tt", on() ? span(100, now()) + "ms" : "0s");
  }
  if (reduced.addEventListener) reduced.addEventListener("change", () => use(setting));

  // runs one animation on `e`; a newer one of the same `kind` on it cancels the older. Nothing is kept after it
  function go(e, frames, time, o = {}) {
    if (!on() || !e?.animate || !e.isConnected) return null;
    const kind = "motion-" + (o.kind ?? "m");
    e[kind]?.cancel();
    const a = e.animate(frames, { duration: ms(time), easing: o.easing ?? EASE, delay: o.delay ? ms(o.delay) : 0, fill: o.delay ? "backwards" : "none" });
    e[kind] = a;
    a.onfinish = a.oncancel = () => { if (e[kind] === a) e[kind] = null; o.done?.(); };
    return a;
  }

  // the layer for copies that fly: over the table, takes no mouse, and nothing that looks for cards finds what is in it
  let fly = null;
  function layer(stage = root?.getElementById("stage")) {
    if (!fly) {
      fly = document.createElement("div");
      fly.id = "fly";
      fly.setAttribute("aria-hidden", "true");
    }
    if (stage && fly.parentNode !== stage) stage.append(fly);
    return fly;
  }

  // where an element is, in the coordinates of the stage (which a CSS transform scales)
  function rect(e, stage = root.getElementById("stage")) {
    const r = e.getBoundingClientRect(), s = stage.getBoundingClientRect();
    const k = stage.offsetWidth ? s.width / stage.offsetWidth : 1;
    return { x: (r.left - s.left) / k, y: (r.top - s.top) / k, w: r.width / k, h: r.height / k };
  }

  // a card as it is drawn now, to read where it is without measuring (left, top and turn are what the page set)
  function place(e) {
    return { x: parseFloat(e.style.left) || 0, y: parseFloat(e.style.top) || 0, w: parseFloat(e.style.width) || e.offsetWidth, h: parseFloat(e.style.height) || e.offsetHeight, turn: turnOf(e.style.transform) };
  }

  // a copy of `e` for the fly layer: no handlers, no id, nothing that `.card[data-id]` would find
  function copy(e) {
    const c = e.cloneNode(true);
    for (const x of [c, ...c.querySelectorAll("[data-id], [title], .can")]) {
      x.removeAttribute("data-id");
      x.removeAttribute("title");
      x.classList.remove("can");
    }
    // a canvas is cloned empty: the steel pictures are copied
    const src = e.querySelectorAll("canvas");
    c.querySelectorAll("canvas").forEach((d, i) => {
      d.width = src[i].width;
      d.height = src[i].height;
      d.getContext("2d").drawImage(src[i], 0, 0);
    });
    c.classList.add("flying");
    return c;
  }

  // a copy of `e` (drawn at `a`, stage coordinates) flies to `b` and is gone; `end` is how it ends there: "fade" or "keep"
  function flight(e, a, b, o = {}) {
    if (!on() || !e || !a || !b) return null;
    const c = copy(e);
    Object.assign(c.style, { left: a.x + "px", top: a.y + "px", width: e.style.width, height: e.style.height, margin: "0", transformOrigin: "0 0", opacity: "", zIndex: "", transition: "none" });
    const k = b.w / a.w;
    layer().append(c);
    return go(c, [
      { transform: "translate(0, 0) scale(1)", opacity: 1 },
      { transform: `translate(${b.x - a.x}px, ${b.y - a.y}px) scale(${k})`, opacity: o.fade === false ? 1 : 0.35 },
    ], o.time ?? 200, { kind: "fly", done: () => c.remove() }) ?? c.remove();
  }

  // a ghost: what was there fades where it was drawn, in the fly layer, and goes `to` a place (its middle) if it has
  // one, or `drop` a little if there is none
  function ghost(e, a, to, time = 160, drop = false) {
    if (!on() || !e || !a) return;
    const c = copy(e);
    Object.assign(c.style, { left: a.x + "px", top: a.y + "px", width: a.w + "px", height: a.h + "px", margin: "0", transition: "none" });
    layer().append(c);
    const turn = `rotate(${a.turn}deg)`;
    const end = to ? `translate(${to.x - (a.x + a.w / 2)}px, ${to.y - (a.y + a.h / 2)}px) ${turn} scale(.6)` : `translate(0px, ${drop ? 8 : 0}px) ${turn}`;
    go(c, [{ transform: turn, opacity: 1 }, { transform: end, opacity: 0 }], time, { kind: "ghost", done: () => c.remove() }) ?? c.remove();
  }

  // an element that came from `s` away (from `shift`), now at its place; `s.fade` if it comes out of nothing
  function slide(e, s, time = 200) {
    const fade = s.fade != null;
    return go(e, [{ transform: from(s), ...(fade ? { opacity: s.fade } : {}) }, { transform: to(s), ...(fade ? { opacity: 1 } : {}) }], time);
  }

  // fades in with a slight rise
  function rise(e, px = 8, time = 140) {
    return go(e, [{ opacity: 0, transform: `translateY(${px}px)` }, { opacity: 1, transform: "none" }], time, { kind: "rise" });
  }

  // the card is measured as if its animations were over: where it will be, not where it seems to be just now
  function settled(e, f) {
    const all = e.getAnimations?.() ?? [];
    const was = all.map((a) => a.currentTime);
    all.forEach((a) => { a.currentTime = a.effect.getComputedTiming().endTime; });
    try { return f(); } finally { all.forEach((a, i) => { a.currentTime = was[i]; }); }
  }

  // a short pulse, for a number that changed
  function pulse(e, k = 1.18, time = 200) {
    return go(e, [{ transform: "scale(1)" }, { transform: `scale(${k})`, offset: 0.35 }, { transform: "scale(1)" }], time, { kind: "pulse" });
  }

  // ---- the table: what its cards and life totals did between one drawing and the next -------------------------------

  // what the table holds that can move, read from what the page set (no measuring): the cards that lie on the table
  // (not those in a window over it) by their id, and the life totals
  function snap(stage) {
    const cards = new Map(), lives = new Map();
    for (const e of stage.querySelectorAll(".layer > .card[data-id]")) if (!cards.has(e.dataset.id)) cards.set(e.dataset.id, { e, ...place(e) });
    for (const e of stage.querySelectorAll("[data-player]")) {
      const l = e.classList.contains("life") ? e : e.querySelector(".life");
      if (l) lives.set(e.dataset.player, { e: l, text: l.textContent });
    }
    const hands = new Map([...stage.querySelectorAll(".back[data-hand]")].map((e) => [+e.dataset.hand, place(e)]));
    return { cards, lives, hands };
  }

  // what is drawn now moves from where it was; `o` has `owner` (card id to the player whose it is), `yards` (card id to
  // the player whose graveyard it is in), `tokens` and `held` (how many cards each player has in hand), all of the board
  // as it is now. Returns what is drawn, for next time
  function glide(stage, before, o) {
    const now = snap(stage);
    now.held = o.held;
    if (!before || !on()) return now;
    const p = plan(before.cards, now.cards);
    const centre = (e) => { const r = place(e); return { x: r.x + r.w / 2, y: r.y + r.h / 2, w: r.w, h: r.h, turn: r.turn }; };
    if (p) {
      for (const [id, s] of p.moved) slide(now.cards.get(id).e, s);
      for (const id of p.came) {
        const c = now.cards.get(id);
        // out of its player's hand if that has fewer cards now (from its middle: which of them it was is not shown), else
        // from the library, or from nothing
        const pid = o.tokens?.has(+id) ? null : o.owner?.get(+id);
        const hand = pid != null && o.held?.get(pid) < before.held?.get(pid) ? before.hands.get(pid) : null;
        const lib = pid == null ? null : stage.querySelector(`.library[data-library="${pid}"]`);
        if (hand || lib) { const l = hand ? { ...hand, x: hand.x + hand.w / 2, y: hand.y + hand.h / 2 } : centre(lib); slide(c.e, { dx: l.x - (c.x + c.w / 2), dy: l.y - (c.y + c.h / 2), from: l.turn, to: c.turn, k: l.w / c.w, fade: 0.4 }, 240); }
        else slide(c.e, { dx: 0, dy: 0, from: c.turn, to: c.turn, k: 0.9, fade: 0 }, 160);
      }
      for (const id of p.gone) {
        const c = before.cards.get(id);
        const yard = o.yards?.has(+id) ? stage.querySelector(`[data-yard="${o.yards.get(+id)}"]`) : null;
        ghost(c.e, c, yard ? centre(yard) : null, yard ? 220 : 140);
      }
    }
    for (const [pid, l] of now.lives) if (before.lives.has(pid) && before.lives.get(pid).text !== l.text) pulse(l.e, 1.15, 220);
    return now;
  }

  // new arrows (`.fresh`, one picture each) grow from where they start: the source is `data-from`, "x y"
  function arrows(stage) {
    for (const e of stage.querySelectorAll("svg.fresh")) {
      e.style.transformOrigin = e.dataset.from.split(" ").map((n) => n + "px").join(" ");
      go(e, [{ transform: "scale(.4)", opacity: 0 }, { transform: "scale(1)", opacity: 1 }], 220, { kind: "grow" });
    }
  }

  // ---- screens and windows ---------------------------------------------------------------------------------------

  // a window that opens over the screen: it fades in and rises a little, as one piece (its veil is hardly seen yet while
  // it moves)
  function window_(w) {
    go(w, [{ opacity: 0, transform: "translateY(12px)" }, { opacity: 1, transform: "none" }], 140, { kind: "open" });
  }

  // the windows (`[data-win]`) that are there now and were not at the last drawing open
  let open = new Set();
  function windows(stage) {
    const now = new Set();
    for (const w of stage.querySelectorAll("[data-win]")) {
      now.add(w.dataset.win);
      if (!open.has(w.dataset.win)) window_(w);
    }
    open = now;
  }

  // a screen of the menus that is not the one before: its words and plates fade in with a slight rise; the steel is
  // under it at once
  let shown = null;
  function screen(stage, name) {
    open = new Set();
    if (name === shown) return;
    shown = name;
    for (const c of stage.children) if (!c.classList.contains("svg-layer") && c.id !== "fly") rise(c, 8, 140);
  }
  const table = () => { shown = null; };

  return { open: window_, snap, glide, arrows, windows, screen, table, factor, span, shift, plan, from, turnOf, MANY, use, on, ms, go, layer, rect, place, copy, flight, ghost, slide, rise, settled, pulse, to };
})();
