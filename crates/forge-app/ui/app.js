// The window: what the game asks (src/seat.rs) and the answers, the menu, the log. The table is drawn by table.js.
"use strict";

(() => {
  const { invoke, convertFileSrc } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const { el, px, rich } = window.Table;
  const stage = document.getElementById("stage");

  const ui = {
    board: null,
    ask: null,
    zone: null,
    picks: [],
    // the card whose ways to be played are shown next to it
    ways: null,
    play: null,
    menu: true,
    log: false,
    over: null,
    status: "",
    decks: [],
    mine: localStorage.getItem("mine") ?? "",
    theirs: localStorage.getItem("theirs") ?? "",
    opponents: Number(localStorage.getItem("opponents") ?? 1),
    picture: (key) => convertFileSrc(key, "card"),
    openZone: (pid) => { ui.zone = pid; draw(); },
    closeZone: () => { ui.zone = null; draw(); },
  };

  function fit() {
    const scale = Math.min(window.innerWidth / 1440, window.innerHeight / 900);
    stage.style.transform = `translate(${(window.innerWidth - 1440 * scale) / 2}px, ${(window.innerHeight - 900 * scale) / 2}px) scale(${scale})`;
  }

  // the question is answered: nothing is asked until the game asks again
  function sent(command, args) {
    ui.ask = null;
    ui.picks = [];
    ui.ways = null;
    ui.zone = null;
    draw();
    invoke(command, args).catch((e) => { ui.status = String(e); draw(); });
  }

  const reply = (picks) => sent("answer", { picks });
  // what is being tried: do it, or take it back
  const confirm = () => sent("confirm");
  const cancel = () => sent("cancel");

  const NAMES = { Attack: ["Attack", "Attack nobody"], Block: ["Block", "No blocks"] };
  // the molten button's word for doing what is tried
  const DO = { cast: "Cast", play: "Play", activate: "Use", special: "Do" };

  // what the question lets be done by clicking the table, and how the table is lit for it
  function play() {
    const a = ui.ask;
    const out = { lit: new Map(), marks: new Map(), litPlayers: new Map(), tags: [], lifeTags: [], tips: new Map(), onCard: () => null, onPlayer: () => null, ghost: null };
    if (!a) return out;
    const t = a.trying;
    if (a.priority) {
      // a card can be played or used in each of these ways; mana sources are not lit, as there would be no end to it
      const byCard = new Map();
      for (const c of a.choices) {
        if (c.card == null || !["play", "cast", "activate", "special", "mana"].includes(c.kind)) continue;
        if (!byCard.has(c.card)) byCard.set(c.card, []);
        byCard.get(c.card).push(c);
        if (c.kind !== "mana") out.lit.set(c.card, "usable");
      }
      // the card whose ways are shown is picked up
      if (ui.ways != null) out.lit.set(ui.ways, "target");
      out.onCard = (id) => {
        const list = byCard.get(id);
        if (!list) return null;
        return () => {
          // the card that is tried, clicked again, is done
          if (t?.confirm && t.preview.card === id) return confirm();
          if (list.length === 1) return reply([list[0].i]);
          ui.ways = ui.ways === id ? null : id;
          ui.zone = null;
          draw();
        };
      };
      if (t?.confirm) {
        const pv = t.preview;
        for (const id of [...pv.tapped, ...pv.used]) out.lit.set(id, "pay");
        for (const id of pv.tapped) out.marks.set(id, "T");
        // what is sacrificed, discarded or exiled to pay
        for (const id of pv.used) out.marks.set(id, "✕");
        for (const tr of pv.triggers) {
          out.lit.set(tr.card, "trigger");
          if (tr.n > 1) out.tags.push([tr.card, "×" + tr.n]);
          if (tr.texts) out.tips.set(tr.card, tr.texts);
        }
        if (pv.card != null) out.lit.set(pv.card, "target");
        for (const l of pv.life) out.lifeTags.push([l.player, l.by]);
        if (pv.item) out.ghost = { card: pv.item.card, targets: pv.item.targets };
        for (const aim of pv.item?.targets ?? []) if (aim.player != null) out.litPlayers.set(aim.player, "target");
      }
      return out;
    }
    // any other question: the cards and players it offers can be clicked
    const byCard = new Map(), byPlayer = new Map();
    for (const c of a.choices) {
      if (c.card != null && c.kind === "card") byCard.set(c.card, c);
      else if (c.card != null) out.lit.set(c.card, "pay");
      if (c.player != null) byPlayer.set(c.player, c);
    }
    const pick = (c) => {
      if (a.max === 1) return reply([c.i]);
      const k = ui.picks.indexOf(c.i);
      if (k >= 0) ui.picks.splice(k, 1);
      else if (ui.picks.length < a.max) ui.picks.push(c.i);
      draw();
    };
    for (const [id, c] of byCard) out.lit.set(id, ui.picks.includes(c.i) ? "target" : "usable");
    for (const [pid, c] of byPlayer) out.litPlayers.set(pid, ui.picks.includes(c.i) ? "target" : "usable");
    out.onCard = (id) => (byCard.has(id) ? () => pick(byCard.get(id)) : null);
    out.onPlayer = (pid) => (byPlayer.has(pid) ? () => pick(byPlayer.get(pid)) : null);
    // a spell that an effect casts chooses its targets too, with no way back
    if (!t && a.asks === "Target" && a.source?.name) out.ghost = { card: a.source, targets: [] };
    if (t) {
      out.ghost = { card: t.card, targets: t.aims };
      for (const aim of t.aims) {
        if (aim.player != null) out.litPlayers.set(aim.player, "target");
        if (aim.card != null) out.lit.set(aim.card, "target");
      }
    }
    return out;
  }

  // the molten button, for what is done most
  function act(text, onclick, enabled = true) {
    const b = el("button", "act" + (text.length > 7 ? " small" : ""));
    b.insertAdjacentHTML("beforeend", window.Skin.billet());
    b.append(el("span", null, null, text));
    b.disabled = !enabled;
    b.onclick = onclick;
    return b;
  }

  // the underlined one under it
  function second(text, onclick) {
    const b = el("button", "second", null, text);
    b.onclick = onclick;
    return b;
  }

  // the cards a choice is about light up while the pointer is on the choice
  function hover(e, card) {
    if (card == null) return;
    const find = () => stage.querySelectorAll(`.card[data-id="${card}"]`);
    e.onmouseenter = () => find().forEach((c) => c.classList.add("look-target"));
    e.onmouseleave = () => find().forEach((c) => c.classList.remove("look-target"));
  }

  function askPanel() {
    const a = ui.ask;
    const panel = el("div", null, { zIndex: 1500 });
    panel.id = "ask";
    if (!a || !a.choices.length) return panel;
    const t = a.trying;
    const words = el("div", "words");
    if (a.refusal) words.append(el("div", "refusal", null, a.refusal));
    const choice = (c, onclick) => {
      const b = el("button", "choice");
      b.append(rich(c.text, 20));
      b.onclick = onclick;
      hover(b, c.card);
      return b;
    };
    // the table is how to act: a choice that is a card or a player drawn there gets no word of its own
    const ACTS = ["play", "cast", "activate", "special", "mana"];
    const clickable = (c) =>
      c.player != null ||
      (c.card != null && (a.priority ? ACTS.includes(c.kind) : c.kind === "card") && !!stage.querySelector(`.card[data-id="${c.card}"]`));
    if (t?.confirm) {
      // what it is, and do it or not: what it taps and triggers is marked on the table
      const said = (t.preview.text ?? "").replace(/\{[^}]*\}/g, "").trim();
      if (said && said.length <= 34) words.append(el("div", "question", null, said));
      const way = a.choices.find((c) => c.i === t.choice)?.way;
      const word = t.preview.kind === "special" && way && way.length <= 9 ? way : DO[t.preview.kind] ?? "Do it";
      panel.append(act(word, confirm), second("Not yet", cancel));
    } else if (a.priority) {
      const pass = a.choices.find((c) => c.kind === "pass");
      const rest = a.choices.filter((c) => c.kind !== "pass" && !c.same && !clickable(c));
      // what makes mana for later comes last
      rest.sort((x, y) => (x.kind === "mana") - (y.kind === "mana"));
      for (const c of rest) words.append(choice(c, () => reply([c.i])));
      const stacked = ui.board?.stack?.length > 0;
      if (pass) panel.append(act(stacked ? "Resolve" : "Pass", () => reply([pass.i])));
      const mine = ui.board?.active === ui.board?.me;
      panel.append(second(mine ? "Pass the turn" : "Pass until my turn", () => sent("pass_turn")));
    } else {
      words.append(el("div", "question", null, a.question));
      const [doIt, none] = NAMES[a.asks] ?? ["Done", "None"];
      // while something is tried, it can be taken back instead
      const back = () => panel.append(second("Not yet", cancel));
      const worded = a.choices.filter((c) => !clickable(c));
      if (!t && a.max === 1 && a.min === 1 && a.choices.length <= 2 && !a.choices.some(clickable) && a.choices.every((c) => c.text.length <= 12)) {
        panel.append(act(a.choices[0].text, () => reply([a.choices[0].i])));
        if (a.choices[1]) panel.append(second(a.choices[1].text, () => reply([a.choices[1].i])));
      } else if (a.max === 1) {
        for (const c of worded) words.append(choice(c, () => reply([c.i])));
        if (a.min === 0 && t) words.append(choice({ text: none }, () => reply([])));
        if (t) back();
        else if (a.min === 0) panel.append(second(none, () => reply([])));
      } else {
        // several, in the order they are picked: on the table or here
        const ok = () => ui.picks.length >= a.min && ui.picks.length <= a.max;
        for (const c of worded) {
          const b = choice(c, () => {
            const k = ui.picks.indexOf(c.i);
            if (k >= 0) ui.picks.splice(k, 1); else ui.picks.push(c.i);
            draw();
          });
          if (ui.picks.includes(c.i)) b.classList.add("on");
          words.append(b);
        }
        panel.append(act(doIt, () => ok() && reply(ui.picks.slice()), ok()));
        if (t) back();
        else if (a.min === 0) panel.append(second(none, () => reply([])));
      }
    }
    panel.prepend(words);
    return panel;
  }

  // the ways a card can be played or used, next to it
  function waysOf(ctx) {
    const a = ui.ask;
    if (ui.ways == null || !a?.priority) return [];
    const list = a.choices.filter((c) => c.card === ui.ways && c.kind !== "pass");
    if (!list.length) return [];
    const [x, y] = ctx.at.get(ui.ways) ?? [1100, 560];
    // over a card in the hand, which is lifted; beside one on the table
    const low = y > 640;
    const left = low ? x - 70 : x + 52;
    const top = low ? 652 - list.length * 33 : Math.max(8, y - list.length * 17);
    const box = el("div", "ways", { left: px(Math.min(left, 1440 - 330)), top: px(top), zIndex: 1450 });
    for (const c of list) {
      const b = el("button", "way can");
      b.append(rich(c.way ?? c.text, 22));
      b.title = c.text;
      b.onclick = (e) => { e.stopPropagation(); reply([c.i]); };
      box.append(b);
    }
    return [box];
  }

  function corner() {
    const out = [];
    const log = el("button", "corner word", { left: "24px", color: "var(--ink-soft)", zIndex: 1600 }, "Log");
    log.onclick = () => { ui.log = !ui.log; draw(); };
    const menu = el("button", "corner word", { left: "86px", color: "var(--ink-soft)", zIndex: 1600 }, "Menu");
    menu.onclick = () => { ui.menu = !ui.menu; draw(); };
    out.push(log, menu);
    if (ui.status) out.push(el("div", "word refusal", { left: "180px", bottom: "26px", top: "auto", fontSize: "19px", zIndex: 1600 }, ui.status));
    return out;
  }

  function overlay(build) {
    const veil = el("div", "overlay veil", { zIndex: 2100 });
    const inner = el("div", "inner");
    veil.append(inner);
    build(inner);
    return veil;
  }

  function logPanel() {
    return overlay((inner) => {
      inner.append(el("div", "panel-title", { position: "absolute", left: "40px", top: "24px", fontSize: "40px" }, "Log"));
      const lines = ui.board?.log ?? [];
      inner.append(el("div", "log word", { position: "absolute", color: "var(--ink-soft)" }, lines.join("\n")));
      const shut = second("Close", () => { ui.log = false; draw(); });
      Object.assign(shut.style, { position: "absolute", right: "40px", top: "24px", left: "auto", bottom: "auto", width: "auto" });
      inner.append(shut);
    });
  }

  function select(options, value, onchange) {
    const s = el("select", "plain");
    for (const o of options) {
      const opt = el("option", null, null, o.text ?? o);
      opt.value = o.value ?? o;
      s.append(opt);
    }
    s.value = value;
    s.onchange = () => onchange(s.value);
    return s;
  }

  function menuPanel() {
    return overlay((inner) => {
      inner.append(el("div", "panel-title", { position: "absolute", left: "120px", top: "40px", fontSize: "64px" }, "RustyForge"));
      const m = el("div", "menu word", { color: "var(--ink)" });
      const pick = (label, control) => { const l = el("label"); l.append(el("span", null, { minWidth: "150px", color: "var(--ink-soft)" }, label), control); return l; };
      const names = ui.decks.length ? ui.decks : [""];
      if (!names.includes(ui.mine)) ui.mine = names[0];
      if (!names.includes(ui.theirs)) ui.theirs = names[Math.min(1, names.length - 1)];
      m.append(pick("Your deck", select(names, ui.mine, (v) => { ui.mine = v; localStorage.setItem("mine", v); })));
      m.append(pick("Theirs", select(names, ui.theirs, (v) => { ui.theirs = v; localStorage.setItem("theirs", v); })));
      const counts = [1, 2, 3].map((n) => ({ value: String(n), text: n === 1 ? "One opponent" : `${n} opponents` }));
      m.append(pick("Against", select(counts, String(ui.opponents), (v) => { ui.opponents = Number(v); localStorage.setItem("opponents", v); })));
      const start = el("button", "plain", { marginTop: "18px" }, ui.board ? "Start a new game" : "Start");
      start.onclick = () => {
        ui.status = "Loading the cards…";
        ui.over = null;
        ui.menu = false;
        ui.board = null;
        ui.ask = null;
        draw();
        invoke("start", { mine: ui.mine, theirs: ui.theirs, opponents: ui.opponents, seed: Date.now() % 1000000 })
          .then(() => { ui.status = ""; draw(); })
          .catch((e) => { ui.status = String(e); ui.menu = true; draw(); });
      };
      m.append(start);
      if (ui.board && !ui.over) {
        const back = el("button", "plain", null, "Back to the game");
        back.onclick = () => { ui.menu = false; draw(); };
        const leave = el("button", "plain", null, "Leave the game");
        leave.onclick = () => { invoke("leave"); ui.menu = false; draw(); };
        m.append(back, leave);
      }
      inner.append(m);
      inner.append(el("div", "credits word", { color: "var(--ink-faint)" },
        "Fonts: Grenze and Grenze Gotisch by the Grenze Project Authors, and the Mana font by Andrew Gioia, all under the " +
        "SIL Open Font License 1.1. The mana symbols are copyright Wizards of the Coast. Card pictures come from Scryfall. " +
        "Magic: The Gathering is copyright Wizards of the Coast; RustyForge is not made or endorsed by them."));
    });
  }

  let drawn = null;
  const aim = el("div", "aim", { zIndex: 950 });

  function draw() {
    ui.play = play();
    drawn = window.Table.draw(stage, ui);
    aim.replaceChildren();
    stage.append(aim, askPanel(), ...waysOf(drawn), ...corner());
    if (ui.over) {
      stage.append(el("div", "banner whose", { zIndex: 1700, fontSize: "72px" }, ui.over));
    }
    if (ui.log) stage.append(logPanel());
    if (ui.menu) stage.append(menuPanel());
  }

  listen("ask", (e) => {
    ui.ask = e.payload;
    ui.board = e.payload.board;
    ui.picks = [];
    ui.ways = null;
    ui.status = "";
    draw();
  });
  listen("over", (e) => {
    ui.ask = null;
    ui.board = e.payload.view;
    ui.over = e.payload.text;
    draw();
  });

  // while a target is chosen, a hot arrow goes from the spell to whatever the pointer is on
  stage.addEventListener("mousemove", (e) => {
    const a = ui.ask;
    if (!drawn?.ghostAt || a?.asks !== "Target") return;
    const box = stage.getBoundingClientRect();
    const scale = box.width / 1440;
    let to = [(e.clientX - box.left) / scale, (e.clientY - box.top) / scale];
    const over = e.target.closest?.(".can");
    if (over?.dataset.id != null) to = drawn.at.get(Number(over.dataset.id)) ?? to;
    else if (over?.dataset.player != null) to = drawn.lives.get(Number(over.dataset.player)) ?? to;
    const from = drawn.ghostAt;
    if (Math.hypot(to[0] - from[0], to[1] - from[1]) < 40) { aim.replaceChildren(); return; }
    const bend = [(from[0] + to[0]) / 2 - (to[1] - from[1]) * 0.18, (from[1] + to[1]) / 2 + (to[0] - from[0]) * 0.18];
    aim.innerHTML = `<svg width="1440" height="900" viewBox="0 0 1440 900" aria-hidden="true" style="position:absolute;left:0;top:0">${window.Skin.arrow(from, bend, to, 11, "hot")}</svg>`;
  });

  // Space or Enter is the molten button; Escape takes back what is tried, or closes what is open
  window.addEventListener("keydown", (e) => {
    if (ui.menu || e.target?.tagName === "SELECT") return;
    if (e.key === " " || e.key === "Enter") {
      const button = stage.querySelector("#ask .act:not([disabled])");
      if (button) { e.preventDefault(); button.click(); }
    } else if (e.key === "Escape") {
      if (ui.ways != null) { ui.ways = null; draw(); }
      else if (ui.zone != null) ui.closeZone();
      else if (ui.log) { ui.log = false; draw(); }
      else if (ui.ask?.trying) cancel();
    }
  });

  window.addEventListener("resize", fit);
  fit();
  draw();
  invoke("decks").then((names) => { ui.decks = names; draw(); }).catch((e) => { ui.status = String(e); draw(); });
  invoke("current").then((a) => {
    if (a) { ui.ask = a; ui.board = a.board; ui.menu = false; draw(); }
  });
})();
