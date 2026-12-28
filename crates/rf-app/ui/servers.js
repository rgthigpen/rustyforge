// Servers on the screens of online play: where a table is opened, adding a server, and opening a tournament. A server's
// password never comes to the page: it only knows that there is one. Names are what a person typed: set as text.
"use strict";

window.Servers = (() => {
  const { el, px } = window.Table;
  const FORMATS = ["Standard", "Pioneer", "Modern", "Legacy", "Vintage", "Pauper"];

  const fresh = () => ({ kind: "duel", format: "Modern", games: 3, rounds: 0, minutes: 50, plays: true, more: false });
  const s = {
    list: [],
    // the address of the server that a table is opened on; null for this computer
    chosen: null,
    // the servers that the line has no room for are listed
    more: false,
    // the server that is added or changed: `{ old, name, address, password, saved, error }`
    form: null,
    tour: fresh(),
  };

  const take = (v) => { s.list = v?.list ?? []; s.chosen = v?.chosen ?? null; };
  const load = (host) => host.invoke("servers").then((v) => { take(v); host.draw(); }).catch(() => {});
  const chosen = () => s.list.find((x) => x.address === s.chosen) ?? null;
  const nameOf = (text) => window.Online.serverName(text, s.list);

  function choose(host, address) {
    s.chosen = address;
    s.more = false;
    host.invoke("server_choose", { address }).then(take).catch(() => {});
    host.draw();
  }

  // a word that is chosen or can be: the look of the kinds and the formats of the setup table
  function choice(text, on, cls, onclick) {
    const b = el("button", cls + (on ? " on" : ""), null, text);
    b.setAttribute("aria-pressed", on);
    b.onclick = onclick;
    return b;
  }

  // a skin's letters are as wide as they are: the line is measured, and what it has no room for goes into "more…"
  function tidy(row, more) {
    const room = 1440 - 16 - row.offsetLeft;
    const hosts = [...row.querySelectorAll(".srv-host:not(.on)")];
    for (const b of hosts) b.hidden = false;
    more.hidden = true;
    for (let i = hosts.length - 1; i >= 0 && row.offsetWidth > room; i -= 1) {
      hosts[i].hidden = true;
      more.hidden = false;
    }
    const chosenOne = row.querySelector(".srv-host.on");
    // the chosen name is set smaller first, and cut only when that is not enough
    let size = chosenOne ? parseFloat(getComputedStyle(chosenOne).fontSize) : 0;
    while (chosenOne && row.offsetWidth > room && size > 22) chosenOne.style.setProperty("font-size", px((size -= 1)), "important");
    let most = 460;
    while (chosenOne && row.offsetWidth > room && most > 120) chosenOne.style.maxWidth = px((most -= 20));
    return hosts.filter((b) => b.hidden).map((b) => b.dataset.address);
  }

  // "host on: This computer / names / Add server", along the crack
  function where(layer, parts, y) {
    const { host } = parts;
    const row = el("div", "kinds srv-where", { position: "absolute", left: "520px", top: px(y) });
    row.append(el("span", "from", null, "host on"));
    row.append(choice("This computer", !chosen(), "kind", () => choose(host, null)));
    for (const x of s.list) {
      const on = x.address === s.chosen;
      const b = choice(x.name, on, "kind srv-host", () => choose(host, x.address));
      b.dataset.address = x.address;
      row.append(b);
      if (on) {
        const change = el("button", "underlined srv-change", null, "Change");
        change.setAttribute("aria-label", `Change ${x.name}`);
        change.onclick = () => edit(parts, x);
        row.append(change);
      }
    }
    const more = el("button", "format more", null, "more…");
    more.setAttribute("aria-expanded", s.more);
    let over = [];
    more.onclick = () => { s.more = !s.more; host.draw(); };
    row.append(more);
    const add = el("button", "format more", null, "Add server");
    add.onclick = () => edit(parts, null);
    row.append(add);
    layer.append(row);
    const measure = () => {
      over = tidy(row, more);
      layer.querySelector(".srv-list")?.remove();
      if (!s.more || !over.length) return;
      const list = el("div", "more-list srv-list", { position: "absolute", left: "1060px", top: px(y + 30) });
      for (const x of s.list.filter((i) => over.includes(i.address))) list.append(choice(x.name, false, "format srv-listed", () => choose(host, x.address)));
      layer.append(list);
    };
    measure();
    document.fonts.ready.then(() => { if (row.isConnected) measure(); });
  }

  // ---- adding a server, changing one -------------------------------------------------------------------------------

  function edit(parts, server) {
    s.form = { old: server?.address ?? null, name: server?.name ?? "", address: server?.address ?? "", password: "", saved: !!server?.password, error: "" };
    s.more = false;
    parts.state.screen = "server";
    parts.host.draw();
  }

  const done = (parts) => { s.form = null; parts.state.screen = "online"; parts.host.draw(); };

  function save(parts) {
    const f = s.form;
    if (!f || f.busy) return;
    f.busy = true;
    const address = window.Online.address(f.address) ?? f.address;
    parts.host.invoke("server_save", { old: f.old, name: f.name, address, password: f.password || null })
      .then((v) => { take(v); done(parts); })
      .catch((e) => { f.busy = false; f.error = String(e); parts.host.draw(); });
  }

  // a hollow as long as an address, with what is typed or pasted into it shown short
  function addressBox(layer, value, x, y, w, h, size, onvalue, short = window.Online.shortAddress) {
    const shown = el("div", "code-slot srv-long", { left: px(x), top: px(y), width: px(w), height: px(h), lineHeight: px(h), fontSize: px(size) }, value ? short(value) : "");
    layer.append(shown);
    const input = el("input", "code-input", { left: px(x), top: px(y), width: px(w), height: px(h) });
    input.setAttribute("aria-label", "Address");
    input.setAttribute("autocomplete", "off");
    input.setAttribute("spellcheck", "false");
    input.value = value;
    input.oninput = () => onvalue(input.value, shown, input);
    layer.append(input);
    return input;
  }

  // an address where it is added: as much of it as there is room for
  const written = (v) => (window.Online.address(v) ?? v).replace(/^RFS1(?=.)/, "RFS1-");

  function field(layer, word, label, x, type, value, holder, oninput) {
    layer.append(word(label, x + 2, 576, "from"));
    const i = el("input", "online-name srv-field", { position: "absolute", left: px(x - 4), top: "606px", width: "430px", height: "84px" });
    i.type = type;
    i.value = value;
    i.placeholder = holder;
    i.setAttribute("aria-label", label === "name" ? "Server name" : "Password");
    i.setAttribute("autocomplete", "off");
    i.oninput = () => oninput(i.value);
    layer.append(i);
    layer.append(el("div", "name-line", { position: "absolute", left: px(x), top: "694px", width: "410px", height: "3px" }));
    return i;
  }

  function form(layer, stage, parts) {
    const { word, button, billet, host } = parts;
    const f = s.form;
    parts.slab(stage, 520, 72, 1470);
    layer.classList.add("lm", "srv");
    stage.append(layer);
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, f.old ? "Change server" : "Add server"));
    layer.append(word("address", 62, 154, "from"));
    const input = addressBox(layer, f.address, 60, 190, 1320, 100, 38, (v, shown) => {
      f.address = v;
      f.error = "";
      shown.textContent = written(v);
    }, written);
    if (f.error) layer.append(word(f.error, 64, 320, "ember wrong-line"));
    else layer.append(button("Paste", 60, 318, "underlined", () => {
      host.invoke("paste_code").then((t) => {
        if (t) { f.address = window.Online.address(t) ?? t.trim(); host.draw(); } else input.focus();
      }).catch(() => {});
    }));
    const name = field(layer, word, "name", 60, "text", f.name, "", (v) => { f.name = v; });
    name.maxLength = 24;
    // a skin's letters are as wide as they are: a long name is set smaller
    const fit = () => {
      name.style.fontSize = "";
      let size = parseFloat(getComputedStyle(name).fontSize);
      while (name.scrollWidth > name.clientWidth && size > 30) name.style.fontSize = px((size -= 2));
    };
    name.addEventListener("input", fit);
    fit();
    document.fonts.ready.then(fit);
    field(layer, word, "password", 560, "password", f.password, f.saved ? "••••••••" : "", (v) => { f.password = v; });
    layer.append(word("only to open tables", 562, 708, "from"));
    layer.append(billet(f.old ? "Save" : "Add", 1150, 700, 268, 76, () => save(parts)));
    if (f.old) {
      const gone = () => host.invoke("server_forget", { address: f.old }).then((v) => { take(v); done(parts); }).catch((e) => { f.error = String(e); host.draw(); });
      const known = s.list.find((x) => x.address === f.old)?.name ?? "this server";
      layer.append(button("Forget server", 0, 838, "corner", () => parts.ask(`Forget ${known}?`, "Forget", "Keep", gone), { left: "auto", right: "24px" }));
    }
    layer.append(button("Back", 24, 838, "corner", () => done(parts)));
    if (!f.address && !f.error) setTimeout(() => { if (input.isConnected) input.focus(); }, 0);
  }

  // ---- opening a tournament ----------------------------------------------------------------------------------------

  function openTour(parts) {
    s.tour.more = false;
    parts.state.screen = "toursetup";
    parts.host.draw();
  }

  // what the app is asked to open
  function asked() {
    const t = s.tour, commander = t.kind === "commander";
    return {
      kind: t.kind, format: commander ? "Any" : t.format, games: commander ? 1 : t.games, planechase: false, communal: false,
      server: s.chosen, tournament: { rounds: t.rounds, minutes: t.minutes, plays: t.plays },
    };
  }

  function tourSetup(layer, stage, parts, more) {
    const { word, button, billet, host } = parts;
    const t = s.tour, commander = t.kind === "commander";
    const at = parts.slab(stage, 300, 72, 250);
    layer.classList.add("lm", "srv");
    stage.append(layer);
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, "Tournament"));
    layer.append(word(chosen()?.name ?? "", 0, 44, "from", { left: "auto", right: "32px" }));
    const line = (cls, x, y, choices, value, set, each) => {
      const row = el("div", cls, { position: "absolute", left: px(x), top: px(y) });
      for (const [text, v] of choices) row.append(choice(text, v === value, each, () => { set(v); t.more = false; host.draw(); }));
      layer.append(row);
      return row;
    };
    line("kinds", 22, Math.round(at(22)) + 6, [["One on one", "duel"], ["Commander", "commander"]], t.kind, (v) => { t.kind = v; }, "kind");
    if (!commander) {
      const names = FORMATS.includes(t.format) ? FORMATS : [...FORMATS, t.format];
      const row = line("formats", 26, Math.round(at(26)) + 56, names.map((n) => [n, n]), t.format, (v) => { t.format = v; }, "format");
      const b = el("button", "format more", null, "more…");
      b.setAttribute("aria-expanded", t.more);
      b.onclick = () => { t.more = !t.more; host.draw(); };
      row.append(b);
      if (t.more) {
        const list = el("div", "more-list", { position: "absolute", left: "760px", top: "420px" });
        for (const name of ["Any", ...more.filter((n) => !names.includes(n))]) list.append(choice(name, name === t.format, "format", () => { t.format = name; t.more = false; host.draw(); }));
        layer.append(list);
      }
    }
    const rows = [
      !commander && ["match", [["One game", 1], ["Best of three", 3], ["Best of five", 5]], "games"],
      ["rounds", [["By players", 0], ["3", 3], ["4", 4], ["5", 5], ["6", 6], ["7", 7]], "rounds"],
      ["time for a round", [["No limit", 0], ["50 minutes", 50], ["60 minutes", 60]], "minutes"],
      ["you", [["Play", true], ["Only organise", false]], "plays"],
    ].filter(Boolean);
    rows.forEach(([label, choices, key], i) => {
      const y = 470 + i * 80;
      layer.append(word(label, 62, y + 12, "from"));
      const row = line("formats srv-flat", 300, y, choices, t[key], (v) => { t[key] = v; }, "format");
      row.setAttribute("role", "group");
      row.setAttribute("aria-label", label);
    });
    layer.append(billet("Open", 1150, 700, 268, 76, parts.open));
    layer.append(button("Back", 24, 838, "corner", () => { parts.state.screen = "online"; host.draw(); }));
  }

  return { state: s, load, chosen, nameOf, where, form, save, done, openTour, tourSetup, asked, addressBox };
})();
