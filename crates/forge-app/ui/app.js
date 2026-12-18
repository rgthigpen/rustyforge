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

  function reply(picks) {
    ui.ask = null;
    ui.picks = [];
    draw();
    invoke("answer", { picks }).catch((e) => { ui.status = String(e); draw(); });
  }

  function passTurn() {
    ui.ask = null;
    draw();
    invoke("pass_turn").catch((e) => { ui.status = String(e); draw(); });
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

  const NAMES = { Attack: ["Attack", "Attack nobody"], Block: ["Block", "No blocks"] };

  function askPanel() {
    const a = ui.ask;
    const panel = el("div", null, { zIndex: 1500 });
    panel.id = "ask";
    if (!a || !a.choices.length) return panel;
    const words = el("div", "words");
    if (a.refusal) words.append(el("div", "refusal", null, a.refusal));
    if (!a.priority) words.append(el("div", "question", null, a.question));
    const choice = (c, onclick) => {
      const b = el("button", "choice");
      b.append(rich(c.text, 20));
      b.onclick = onclick;
      hover(b, c.card);
      return b;
    };
    if (a.priority) {
      const pass = a.choices.find((c) => c.kind === "pass");
      const rest = a.choices.filter((c) => c.kind !== "pass");
      // what makes mana for later comes last
      rest.sort((x, y) => (x.kind === "mana") - (y.kind === "mana"));
      for (const c of rest) words.append(choice(c, () => reply([c.i])));
      const stacked = ui.board?.stack?.length > 0;
      if (pass) panel.append(act(stacked ? "Resolve" : "Pass", () => reply([pass.i])));
      const mine = ui.board?.active === ui.board?.me;
      panel.append(second(mine ? "Pass the turn" : "Pass until my turn", passTurn));
    } else if (a.max === 1 && a.min === 1 && a.choices.length <= 2 && a.choices.every((c) => c.text.length <= 12)) {
      panel.append(act(a.choices[0].text, () => reply([a.choices[0].i])));
      if (a.choices[1]) panel.append(second(a.choices[1].text, () => reply([a.choices[1].i])));
    } else if (a.max === 1) {
      for (const c of a.choices) words.append(choice(c, () => reply([c.i])));
      if (a.min === 0) panel.append(second((NAMES[a.asks] ?? [])[1] ?? "None", () => reply([])));
    } else {
      // several, in the order they are picked
      const [doIt, none] = NAMES[a.asks] ?? ["Done", "None"];
      const ok = () => ui.picks.length >= a.min && ui.picks.length <= a.max;
      const button = act(doIt, () => ok() && reply(ui.picks.slice()), ok());
      for (const c of a.choices) {
        const b = choice(c, () => {
          const k = ui.picks.indexOf(c.i);
          if (k >= 0) ui.picks.splice(k, 1); else ui.picks.push(c.i);
          b.classList.toggle("on", k < 0);
          button.disabled = !ok();
        });
        if (ui.picks.includes(c.i)) b.classList.add("on");
        words.append(b);
      }
      panel.append(button);
      if (a.min === 0) panel.append(second(none, () => reply([])));
    }
    panel.prepend(words);
    return panel;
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

  function draw() {
    window.Table.draw(stage, ui);
    stage.append(askPanel(), ...corner());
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
    ui.status = "";
    draw();
  });
  listen("over", (e) => {
    ui.ask = null;
    ui.board = e.payload.view;
    ui.over = e.payload.text;
    draw();
  });

  window.addEventListener("resize", fit);
  fit();
  draw();
  invoke("decks").then((names) => { ui.decks = names; draw(); }).catch((e) => { ui.status = String(e); draw(); });
  invoke("current").then((a) => {
    if (a) { ui.ask = a; ui.board = a.board; ui.menu = false; draw(); }
  });
})();
