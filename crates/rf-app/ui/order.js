"use strict";
// The window for putting things in order, and for choosing which replacement effect applies first: a steel plate over a
// dark scrim, with the effects or cards as their cards, fanned like a stack. They are dragged (or moved with the arrow
// keys) into their order; replacements are only clicked.
//
// The order is kept as a list of the choices' numbers, left to right, and that list is the answer, turned round where
// the page draws it the other way round from the engine's (`words`). What the left end is differs from question to
// question (`ENDS`):
//   OrderTriggers, OrderCopies  the order they go on the stack: the left one resolves last
//   ScryTop                     the order on top of the library: the left one is the top card
//   Bottom                      they go under the library one after the other: the right one is the bottom card
//   OpeningHand                 the order they are used in
//   Arrange                     where the question says where the cards go (the top or bottom of a library, a
//                               graveyard): the left one ends up on top. Else the order things are done in
window.Order = (() => {
  const { el, px } = window.Table;
  const W = 1440, PLATE = { x: 90, y: 90, w: 1260, h: 720 }, AREA = 1100, SIZE = 220;

  // ---- what needs no page: where the cards lie, and what is answered ----------------------------------------------

  // the size of the cards and the step from one to the next: fanned over each other to order, apart to pick
  function geometry(n, fan) {
    if (n < 2) return { size: SIZE, step: 0, total: SIZE };
    const size = fan ? Math.min(SIZE, AREA / (1 + (n - 1) * 0.4)) : Math.min(SIZE, (AREA - 24 * (n - 1)) / n);
    const step = fan ? Math.min(size * 0.72, (AREA - size) / (n - 1)) : Math.min(size + 28, (AREA - size) / (n - 1));
    return { size, step, total: size + (n - 1) * step };
  }

  // the place a card dragged to `x` (its left edge, relative to the first slot) is dropped in
  const slotAt = (x, step, n) => (step <= 0 ? 0 : Math.max(0, Math.min(n - 1, Math.round(x / step))));

  // the list with the one at `from` taken out and put at `to`
  function moved(list, from, to) {
    const out = list.slice();
    out.splice(to, 0, out.splice(from, 1)[0]);
    return out;
  }

  // what is sent to the engine for an order on the screen: the numbers of the choices in the engine's order
  const answer = (list, turned) => (turned ? list.slice().reverse() : list.slice());

  // for each question: the title, what the ends are, and the button
  const ENDS = {
    OrderTriggers: ["Order your triggers", "resolves last", "resolves first", "Stack them"],
    OrderCopies: ["Order the copies", "resolves last", "resolves first", "Stack them"],
    ScryTop: ["Order the top of your library", "Top", "Bottom", "Done"],
    Bottom: ["Order for the bottom", "Top", "Bottom", "Bottom them"],
    OpeningHand: ["Order of use", "First", "Last", "Use them"],
    Arrange: ["Put in order", "First", "Last", "Done"],
  };

  // the words of a question's window. An `Arrange` that says where the cards go brings them: a title, then what the
  // first and what the last of the choices end up as. Where the last ends up on top, the page draws the list turned
  // round, so that "Top" is on the left
  function words(a) {
    const [heading, first, last, done] = ENDS[a.asks] ?? ["Which applies first"];
    if (a.asks !== "Arrange" || !a.about) return { heading, first, last, done, turned: false };
    const [title, from, to] = a.about.split("\n");
    const turned = to === "Top";
    return { heading: title, first: turned ? to : from, last: turned ? from : to, done, turned };
  }

  // ---- the window -----------------------------------------------------------------------------------------------

  // one list per question, kept while the page draws again
  const kept = { ask: null, list: [], focus: null };

  // `o`: the question, the board's picture of a card, a choice's face, and what to do to answer, to draw again and, where
  // the cards were picked first, to go back to picking
  function view(o) {
    const a = o.ask;
    const pick = a.asks === "Replacement";
    const { heading, first, last, done, turned } = words(a);
    // the list as it is drawn, left to right
    if (kept.ask !== a) Object.assign(kept, { ask: a, list: answer(a.choices.map((c) => c.i), turned), focus: null });
    const n = a.choices.length;
    const choice = (i) => a.choices.find((c) => c.i === i);
    const G = geometry(n, !pick);
    const x0 = PLATE.x + (PLATE.w - G.total) / 2, y0 = PLATE.y + 180;
    const H = Math.round(G.size * 1.4);
    const veil = el("div", "order-window", { position: "absolute", left: "0px", top: "0px", width: px(W), height: "900px", zIndex: 1300 });
    veil.dataset.win = "order";
    veil.append(el("div", "dk-scrim", { position: "absolute", left: "0px", top: "0px", width: px(W), height: "900px" }));
    const plate = el("div", "dk-plate", { position: "absolute", left: px(PLATE.x), top: px(PLATE.y), width: px(PLATE.w), height: px(PLATE.h), overflow: "hidden", borderRadius: "6px" });
    plate.append(window.Steel(window.Skin.slab()));
    plate.firstChild.style.cssText = `position:absolute;left:${-PLATE.x}px;top:${-PLATE.y}px`;
    veil.append(plate);
    const inner = el("div", "inner", { position: "absolute", left: "0px", top: "0px", width: px(W), height: "900px" });
    veil.append(inner);
    const from = a.source?.name ? ` (${a.source.name})` : "";
    inner.append(el("h2", "dk-adv-title", { position: "absolute", left: px(PLATE.x + 44), top: px(PLATE.y + 24), margin: "0", fontSize: heading.length + from.length > 48 ? "36px" : "50px", whiteSpace: "nowrap" }, heading + from));

    // which event the replacement effects are about, engraved over the cards
    if (pick && a.about) {
      const text = `${a.about[0].toUpperCase()}${a.about.slice(1)} \u2014 which applies first?`;
      inner.append(el("div", "dk-adv-label order-about", { position: "absolute", left: px(PLATE.x + 44), top: px(PLATE.y + 118), width: px(PLATE.w - 88), fontSize: "30px", textAlign: "left" }, text));
    }

    // which end is which, engraved over the cards
    if (!pick) {
      const left = x0, right = x0 + G.total;
      const bar = (label, align, x, w) => el("div", "dk-adv-label order-end", { position: "absolute", left: px(x), top: px(PLATE.y + 118), width: px(w), fontSize: "26px", textAlign: align }, label);
      inner.append(bar(first, "left", left, 300), bar(last, "right", right - 300, 300));
      inner.append(el("div", "order-rule", { position: "absolute", left: px(left), top: px(PLATE.y + 160), width: px(G.total) }));
    }

    const ctx = { layer: inner, at: new Map(), lit: new Map(), marks: new Map(), tips: new Map(), picture: o.picture, onCard: null };
    const parts = new Map();
    const place = (i, slot, lift) => {
      const p = parts.get(i), left = x0 + slot * G.step;
      p.card.style.left = px(left);
      p.card.style.top = px(y0 - (lift ? 18 : 0));
      p.card.style.zIndex = String(lift ? 900 : 20 + slot);
      p.cap.style.left = px(left);
      p.cap.style.width = px(slot === n - 1 || pick ? G.size : Math.max(96, G.step - 8));
    };
    for (const i of kept.list) {
      const c = choice(i);
      const face = o.faceOf(c);
      let card;
      if (face) {
        card = window.Table.card({ ...face, tapped: false }, G.size, { x: x0, y: y0, upright: true, z: 20 }, ctx);
      } else {
        const who = o.board.players[c.player];
        card = el("div", "card order-plain", { width: px(G.size), height: px(H), fontSize: "30px" }, who ? (who.me ? "You" : who.name) : c.text);
        inner.append(card);
      }
      card.classList.add("order-card");
      card.tabIndex = 0;
      card.setAttribute("role", "button");
      // what the effect is, under its card; a card whose face is hidden says only that
      const says = c.what ?? (a.asks === "OrderCopies" ? (face?.name ?? c.text ?? "") : "");
      const cap = el("div", "order-cap", { position: "absolute", top: px(y0 + H + 12), fontSize: n > 6 ? "14px" : "17px" }, says);
      cap.title = c.what ?? "";
      inner.append(cap);
      parts.set(i, { card, cap, c });
    }

    const commit = (list, focus) => { kept.list = list; kept.focus = focus; o.redraw(); };
    kept.list.forEach((i, slot) => {
      const p = parts.get(i);
      place(i, slot, false);
      const name = p.c.what ? `${o.faceOf(p.c)?.name ?? "Card"}: ${p.c.what}` : (o.faceOf(p.c)?.name ?? p.c.text ?? "choice");
      p.card.setAttribute("aria-label", pick ? `${name}. Choose to apply first` : `${name}. Place ${slot + 1} of ${n}, ${slot === n - 1 ? last : slot === 0 ? first : "in between"}. Arrow keys move it`);
      p.card.classList.add("can");
      if (kept.focus === i) setTimeout(() => p.card.focus(), 0);
      if (pick) {
        p.card.onclick = (e) => { e.stopPropagation(); o.reply([i]); };
        p.card.onkeydown = (e) => {
          if (e.key === "Enter" || e.key === " ") { e.preventDefault(); o.reply([i]); }
          else if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
            const to = kept.list[Math.max(0, Math.min(n - 1, slot + (e.key === "ArrowLeft" ? -1 : 1)))];
            parts.get(to).card.focus();
          }
        };
        return;
      }
      // keys: the arrows move the card one place, Home and End to the ends
      p.card.onkeydown = (e) => {
        const to = { ArrowLeft: slot - 1, ArrowRight: slot + 1, Home: 0, End: n - 1 }[e.key];
        if (to == null) return;
        e.preventDefault();
        if (to >= 0 && to < n && to !== slot) commit(moved(kept.list, slot, to), i);
      };
      // the mouse and fingers: it follows the pointer, and the others slide apart to make room
      p.card.onpointerdown = (e) => {
        if (e.button > 0) return;
        const scale = veil.getBoundingClientRect().width / W;
        const startX = e.clientX, base = x0 + slot * G.step;
        let slotNow = slot, dragging = false;
        p.card.setPointerCapture(e.pointerId);
        const others = () => kept.list.filter((j) => j !== i);
        const layout = (target) => {
          const order = others();
          order.splice(target, 0, i);
          order.forEach((j, s) => { if (j !== i) place(j, s, false); });
        };
        p.card.onpointermove = (ev) => {
          const dx = (ev.clientX - startX) / scale;
          if (!dragging && Math.abs(dx) < 5) return;
          if (!dragging) {
            dragging = true;
            veil.classList.add("dragging");
            p.card.classList.add("held");
            for (const q of parts.values()) q.card.classList.add("slides"), q.cap.classList.add("slides");
            p.card.classList.remove("slides");
            p.cap.classList.remove("slides");
          }
          const left = Math.max(x0 - G.size / 2, Math.min(x0 + G.total - G.size / 2, base + dx));
          p.card.style.left = px(left);
          p.card.style.top = px(y0 - 18);
          p.card.style.zIndex = "900";
          slotNow = slotAt(left - x0, G.step, n);
          layout(slotNow);
          // its text follows it into the place it is going to
          p.cap.style.left = px(x0 + slotNow * G.step);
        };
        const end = () => {
          p.card.onpointermove = null;
          p.card.onpointerup = null;
          p.card.onpointercancel = null;
          if (!dragging) return;
          // the click that ends a drag is not one
          p.card.addEventListener("click", (c) => c.stopImmediatePropagation(), { capture: true, once: true });
          commit(moved(kept.list, slot, slotNow), i);
        };
        p.card.onpointerup = end;
        p.card.onpointercancel = end;
      };
    });

    if (!pick) {
      const f = window.Skin.fit(done, 54);
      const go = el("button", "billet", { position: "absolute", left: px(PLATE.x + PLATE.w - 44 - f.w), top: px(PLATE.y + PLATE.h - 40 - f.h), width: px(f.w), height: px(f.h), fontSize: "54px", lineHeight: px(f.h) });
      go.insertAdjacentHTML("beforeend", window.Skin.billet(f.w, f.h));
      go.append(el("span", null, null, done));
      // Enter presses it for the cards of a library or a hand; the stack is only stacked by the button itself
      if (!["OrderTriggers", "OrderCopies"].includes(a.asks)) go.classList.add("enter");
      go.onclick = () => o.reply(answer(kept.list, turned));
      inner.append(go);
      if (o.back) {
        const back = el("button", "second", { position: "absolute", left: px(PLATE.x + 44), top: px(PLATE.y + PLATE.h - 80), right: "auto", bottom: "auto", width: "auto" }, "Back");
        back.onclick = () => o.back();
        inner.append(back);
      }
    }
    // the table can be looked at before deciding; the order dragged so far is kept
    const peek = el("button", "second spread-peek", null, "Table");
    peek.onclick = () => o.peek();
    veil.append(peek);
    return veil;
  }

  return { ENDS, words, view, geometry, slotAt, moved, answer };
})();
