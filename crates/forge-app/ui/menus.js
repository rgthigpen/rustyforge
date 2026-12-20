// The menus: the main menu, the setup table that every kind of game is chosen on, the deck picker, the settings and
// the credits. Where things lie is here and in menus.css; how they look is the skin's.
"use strict";

window.Menus = (() => {
  const { el, px } = window.Table;
  const W = 1440;

  const KINDS_MANY = ["ffa", "commander", "brawl", "oathbreaker", "tiny"];
  const MATCH = { 1: "One game", 3: "Best of three", 5: "Best of five" };
  // what is shown in a seat for a deck that is made when the game starts
  const RANDOM_NAMES = { "random:colors": "Random deck", "random:commander": "Random commander", "random:cardbased": "Random card-based" };

  const m = {
    screen: "main",
    catalog: null,
    setup: null,
    settings: null,
    problems: {},
    // the deck picker: whose deck, which tab, what is typed, what is picked, how far it is scrolled
    pick: null,
    more: false,
    // a question before something is left: { text, yes, no, go }
    ask: null,
    status: "",
    loading: true,
    // the version that was downloaded and waits for a restart, if any
    update: null,
  };
  let host = null;

  // ---- data ---------------------------------------------------------------------------------------------------

  const kindOf = () => m.catalog?.kinds.find((k) => k.key === m.setup?.kind) ?? { key: "duel", name: "One on one", commander: false, opponents: 1 };
  const many = () => KINDS_MANY.includes(m.setup?.kind);
  const deckById = (id) => m.catalog?.decks.find((d) => d.id === id);

  function save() {
    if (m.setup) host.invoke("save_setup", { setup: m.setup }).catch(() => {});
  }

  // what is wrong with each deck for the game chosen now
  let asking = 0;
  function refresh() {
    if (!m.setup) return;
    const n = ++asking;
    host.invoke("problems", { kind: m.setup.kind, format: m.setup.format })
      .then((p) => { if (n === asking) { m.problems = p; host.draw(); } })
      .catch((e) => { m.status = String(e); host.draw(); });
  }

  // a deck that does not suit the kind of game is changed for a random one of the right sort
  function fitDecks() {
    const commander = kindOf().commander;
    for (const seat of [m.setup.you, ...m.setup.seats]) {
      const d = deckById(seat.deck);
      const random = seat.deck.startsWith("random:");
      if (random) {
        if (!commander) seat.deck = "random:colors";
        else if (seat.deck === "random:colors") seat.deck = "random:commander";
      } else if (!d || (d.commanders.length > 0) !== commander) {
        seat.deck = commander ? "random:commander" : "random:colors";
      }
    }
  }

  function load(h) {
    host = h;
    host.invoke("update_ready").then((v) => { m.update = v; host.draw(); }).catch(() => {});
    host.invoke("catalog").then((c) => {
      m.catalog = c;
      m.settings = c.settings;
      host.look?.();
      m.setup = c.setup;
      while (m.setup.seats.length < 3) m.setup.seats.push({ name: ["Ada", "Ben", "Cleo"][m.setup.seats.length], seated: true, ai: "Default", deck: "random:colors", bracket: 5 });
      fitDecks();
      m.loading = false;
      refresh();
      host.draw();
    }).catch((e) => { m.status = String(e); m.loading = false; host.draw(); });
  }

  // ---- pieces -------------------------------------------------------------------------------------------------

  function word(text, x, y, cls, style = {}) {
    return el("div", "mword " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);
  }

  function button(text, x, y, cls, onclick, style = {}) {
    const b = el("button", "mbutton " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);
    if (onclick) b.onclick = onclick;
    return b;
  }

  // the molten billet: it hugs its word and sits at the right of the place `w` wide that is kept for it, so that it
  // covers nothing beside it
  function billet(text, x, y, w, size, onclick) {
    const room = Math.round((w * 136) / 268);
    const f = window.Skin.fit(text, size);
    const bw = Math.min(f.w, w), bh = f.h;
    const b = el("button", "billet", { left: px(x + w - bw), top: px(y + (room - bh) / 2), width: px(bw), height: px(bh), fontSize: px(size), lineHeight: px(bh) });
    b.insertAdjacentHTML("beforeend", window.Skin.billet(bw, bh));
    b.append(el("span", null, null, text));
    b.onclick = onclick;
    return b;
  }

  // a deck lying on the table: the pile, with its top card face up (or a "?" for one that is made at random)
  function deckPile(layer, d, x, y, size, turn, o = {}) {
    const h = Math.round(size * 1.4);
    layer.append(el("div", "pile", { left: px(x + 8), top: px(y + 10), width: px(size), height: px(h), transform: `rotate(${turn + 2}deg)` }));
    if (!d || !d.top) {
      layer.append(el("div", "unknown", { left: px(x), top: px(y), width: px(size), height: px(h), lineHeight: px(h), fontSize: px(Math.round(size * 0.62)), transform: `rotate(${turn}deg)` }, "?"));
    } else {
      const ctx = { layer, lit: new Map(), at: new Map(), picture: host.picture };
      window.Table.card({ ...d.top, id: undefined }, size, { x, y, turn, upright: true, bare: true, look: o.look }, ctx);
    }
    const spot = el("button", "deck-spot" + (o.on ? " on" : ""), { left: px(x), top: px(y), width: px(size), height: px(h), transform: `rotate(${turn}deg)` });
    spot.setAttribute("aria-label", o.label ?? "");
    if (o.onclick) spot.onclick = o.onclick;
    if (o.ondblclick) spot.ondblclick = o.ondblclick;
    layer.append(spot);
  }

  // colour identity: Mana's symbols struck into round pips
  function pips(layer, colors, x, y, d) {
    [...(colors || "")].forEach((c, i) => {
      const p = window.Table.pip(c, d, "mpip");
      Object.assign(p.style, { position: "absolute", left: px(x + i * (d + 8)), top: px(y) });
      layer.append(p);
    });
  }

  // a question in the steel before something is left
  function askPanel(layer) {
    const a = m.ask;
    layer.append(el("div", "mveil"));
    layer.append(word(a.text, 420, 330, "ask-line" + (a.text.length > 28 ? " long" : "")));
    layer.append(billet(a.yes, 586, 430, 268, 56, () => { m.ask = null; a.go(); }));
    layer.append(button(a.no, 586, 584, "underlined", () => { m.ask = null; host.draw(); }, { width: "268px", textAlign: "center" }));
  }

  // the game that is being played, if there is one, and not over
  const inGame = () => host.ui.board && !host.ui.over;

  // the same question for another screen: `go` runs on yes
  const ask = (text, yes, no, go) => { m.ask = { text, yes, no, go }; host.draw(); };

  function leaveFirst(text, go) {
    if (!inGame()) return go();
    m.ask = { text, yes: "Leave it", no: "Stay", go };
    host.draw();
  }

  // ---- the main menu ------------------------------------------------------------------------------------------

  // the crack runs uphill; the forge's heat comes up it from the left and pours out as the billet
  const C = [[-20, 650], [100, 632], [190, 642], [300, 612], [420, 606], [530, 584], [650, 588], [770, 562], [890, 566], [1010, 540], [1130, 544], [1250, 518], [1460, 506]];
  function crackAt(x) {
    for (let i = 1; i < C.length; i += 1) if (x <= C[i][0]) { const [a, b] = [C[i - 1], C[i]]; return a[1] + ((b[1] - a[1]) * (x - a[0])) / (b[0] - a[0]); }
    return C[C.length - 1][1];
  }

  function mainMenu(layer, stage) {
    stage.append(window.Steel(window.Skin.slab({
      crack: C, cut: 20,
      glows: [{ pts: C.slice(0, 7), w: 46, o: 0.75 }, { pts: [[60, 560], [300, 520], [520, 500]], w: 120, o: 0.22 }],
      warm: C.slice(0, 7), hot: C.slice(1, 7), white: C.slice(3, 7),
      sparks: [[520, 392, 2.5, 1], [548, 362, 2, 0], [500, 340, 1.6, 1], [566, 410, 1.8, 0], [470, 372, 1.4, 1], [590, 336, 1.3, 0]],
    })));
    stage.lastChild.classList.add("svg-layer");
    stage.append(layer);
    const title = el("h1", "engraved title", { left: "52px", top: "86px" }, "RustyForge");
    layer.append(title);
    if (inGame()) paused(layer);
    layer.append(billet("Play", 92, 404, 420, 112, () => leaveFirst("Leave the game in progress?", openSetup)));
    const items = [["Settings", true, 446, () => { m.screen = "settings"; host.draw(); }], ["Decks", true, 664, openDecks], ["Draft and Sealed", true, 832, () => window.Limited.open(host)], ["Online with friends", false, 1210]];
    for (const [name, live, x, go] of items) {
      const b = button(name, x, crackAt(x) + (live ? 12 : 22), live ? "item" : "item later", go);
      b.disabled = !live;
      layer.append(b);
    }
    layer.append(word("later", 1216, crackAt(1216) + 60, "later-word"));
    layer.append(button("Quit", 24, 838, "corner", () => leaveFirst("Leave the game and quit?", () => host.invoke("quit"))));
    layer.append(button("Credits", 104, 838, "corner dim", () => { m.screen = "credits"; host.draw(); }));
    if (m.status) layer.append(word(m.status, 260, 846, "ember small"));
    const ready = window.Update.line(m.update);
    if (ready) {
      const bar = el("div", "update", { left: "700px", top: "838px" });
      const go = el("button", "mbutton underlined", null, "Restart");
      go.onclick = () => leaveFirst("Leave the game and restart?", () => host.invoke("update_restart").catch((e) => { m.status = String(e); host.draw(); }));
      bar.append(el("span", "mword ember small", null, ready), go);
      layer.append(bar);
    }
    layer.append(word(window.Update.running(m.catalog?.version), 1300, 848, "dim small"));
  }

  // the paused game lies on the steel: whose turn, the life totals, yours big, your commander
  function paused(layer) {
    const b = host.ui.board;
    const me = b.players[b.me];
    const foes = b.players.filter((p) => p !== me);
    const go = el("a", "paused", { left: "866px", top: "48px", width: "560px", height: "420px" });
    go.setAttribute("aria-label", "Back to the game");
    go.onclick = () => host.back();
    const active = b.players[b.active];
    go.append(el("span", "whose-turn", { left: "14px", top: "10px" }, active?.me ? "Your turn" : `${active?.name ?? ""}'s turn`));
    const spots = foes.length === 1 ? [[14, 64]] : [[14, 64], [178, 52], [342, 64]];
    foes.slice(0, 3).forEach((p, i) => {
      const f = el("span", "foe" + (p.lost ? " lost" : ""), { left: px(spots[i][0]), top: px(spots[i][1]) });
      f.append(el("span", "foe-name", null, p.name), el("span", "foe-life", null, String(p.life)));
      go.append(f);
    });
    go.append(el("span", "my-life", { left: "6px", top: "186px" }, String(me.life)));
    go.append(el("span", "underlined back-word", { left: "14px", top: "362px" }, "Back to the game"));
    layer.append(go);
    const leader = [...(me.command ?? []), ...(me.battlefield ?? [])].find((c) => c.commander && c.name);
    if (leader) {
      const ctx = { layer, lit: new Map(), at: new Map(), picture: host.picture };
      const e = window.Table.card({ ...leader, id: undefined, tapped: false }, 104, { x: 1146, y: 236, turn: 4, upright: true, bare: true }, ctx);
      e.style.pointerEvents = "none";
    }
  }

  // ---- the setup table ----------------------------------------------------------------------------------------

  function openSetup() {
    m.screen = "setup";
    m.more = false;
    host.draw();
  }

  // the crack: the game is chosen along it, and it burns up to the chosen kind
  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5];
  const crackY = (x) => 418 - x * 0.07;
  function along(from, to) {
    const at = [from];
    for (let x = 90 * Math.ceil((from + 1) / 90); x < to; x += 90) at.push(x);
    at.push(to);
    return at.map((x) => [x, crackY(x) + (x % 90 === 0 ? JAG[(((x / 90) % 10) + 10) % 10] : 0)]);
  }
  function fork(pts, x) {
    return pts.map(([a, y]) => [a - pts[0][0] + x, y > 0 ? (y * (crackY(x) + 2)) / pts[0][1] : y]);
  }
  const [F1, F2] = [438, 962];
  const LEFT = fork([[438, 389], [452, 338], [428, 286], [440, 226], [414, 168], [426, 104], [400, 48], [408, -24]], F1);
  const RIGHT = fork([[962, 350], [946, 300], [976, 250], [964, 190], [994, 136], [984, 76], [1012, 30], [1004, -24]], F2);

  function randomName(seatDeck) {
    const kind = kindOf();
    if (seatDeck === "random:cardbased") return kind.key === "commander" ? "Random card-based deck" : `Random card-based ${kind.name} deck`;
    if (kind.commander) return kind.key === "commander" ? "Random commander deck" : `Random ${kind.name} deck`;
    return m.setup.format === "Any" ? "Random deck" : `Random ${m.setup.format} deck`;
  }

  function setupTable(layer, stage) {
    const s = m.setup;
    const kind = kindOf();
    const multi = many();
    // the game types struck along the crack, the chosen one big
    const kinds = el("div", "kinds", { left: "22px", top: "422px" });
    let kx = 22;
    let hot = 300;
    m.catalog.kinds.forEach((k, i) => {
      const on = k.key === s.kind;
      const b = el("button", "kind" + (on ? " on" : ""), { marginLeft: i === 2 ? "26px" : "0px" }, k.name);
      b.setAttribute("aria-pressed", on);
      b.onclick = () => { s.kind = k.key; fitDecks(); save(); refresh(); host.draw(); };
      kinds.append(b);
      const w = k.name.length * (on ? 21 : 9.4) + 8;
      if (on) hot = kx + (i === 2 ? 26 : 0) + w;
      kx += w + 22 + (i === 2 ? 26 : 0);
    });
    const plates = multi ? [
      { pts: [[-20, -20], ...LEFT.slice().reverse(), ...along(-20, F1).reverse()], shade: s.seats[0].seated ? 0.26 : 0.5 },
      { pts: [...LEFT, ...RIGHT.slice().reverse(), ...along(F1, F2).reverse()], shade: s.seats[1].seated ? 0.1 : 0.5 },
      { pts: [...RIGHT, [1460, -24], ...along(F2, 1460).reverse()], shade: s.seats[2].seated ? 0.34 : 0.5 },
    ] : [];
    stage.append(window.Steel(window.Skin.slab({
      crack: along(-20, 1460), forks: multi ? [LEFT, RIGHT] : [], plates,
      glows: [{ pts: along(-20, hot), w: 40, o: 0.6 }],
      warm: along(-20, hot), hot: along(Math.max(-20, hot - 260), hot), white: along(hot - 150, hot - 6),
    })));
    stage.lastChild.classList.add("svg-layer");
    stage.append(layer);
    layer.append(kinds);
    // formats, only where the deck rules come from a format: struck just under the crack
    if (!kind.commander) {
      const row = el("div", "formats", { left: "26px", top: "472px" });
      const names = ["Any", ...m.catalog.formats.main];
      const shownMore = m.catalog.formats.more.includes(s.format);
      if (shownMore) names.push(s.format);
      for (const name of names) {
        const b = el("button", "format" + (name === s.format ? " on" : ""), null, name);
        b.setAttribute("aria-pressed", name === s.format);
        b.onclick = () => { s.format = name; m.more = false; save(); refresh(); host.draw(); };
        row.append(b);
      }
      if (m.catalog.formats.more.length) {
        const more = el("button", "format more", null, "more…");
        more.onclick = () => { m.more = !m.more; host.draw(); };
        row.append(more);
      }
      layer.append(row);
      if (m.more) {
        const list = el("div", "more-list", { left: "760px", top: "520px" });
        for (const name of m.catalog.formats.more) {
          const b = el("button", "format" + (name === s.format ? " on" : ""), null, name);
          b.onclick = () => { s.format = name; m.more = false; save(); refresh(); host.draw(); };
          list.append(b);
        }
        layer.append(list);
      }
    }
    // the opponents across the crack
    const seats = multi ? [[0, 26], [1, 486], [2, 1036]] : [[0, 26]];
    seats.forEach(([i, sx], k) => seatAcross(layer, i, sx, k, !multi));
    // you, below, where your life will be
    layer.append(el("div", "engraved you-name", { left: "22px", top: "510px" }, "You"));
    const mine = s.you.deck;
    const d = deckById(mine);
    deckPile(layer, d, 330, 528, 180, -2, { label: "Your deck", onclick: () => openPicker(-1) });
    const name = d ? d.name : randomName(mine);
    layer.append(word(name, 560, 540, "deck-name big"));
    if (d) {
      layer.append(word(d.yours ? "Your deck" : "Forge's deck", 564, 610, "from"));
      pips(layer, d.colors, 564, 650, 36);
    } else if (kind.commander) bracket(layer, s.you, 566, 610);
    const fault = problemOf(mine);
    if (fault) layer.append(word(fault[0], 564, 708, "ember", { title: fault[1] }));
    layer.append(billet("Start", 1168, 706, 268, 66, start));
    layer.append(button(MATCH[s.games] ?? "One game", 1168, 836, "underlined match", () => {
      s.games = s.games === 1 ? 3 : s.games === 3 ? 5 : 1; save(); host.draw();
    }, { width: "268px", textAlign: "center" }));
    layer.append(button("Back", 24, 838, "corner", () => { m.screen = "main"; host.draw(); }));
    if (m.status) layer.append(word(m.status, 560, 760, "ember small wrap"));
  }

  function problemOf(id) {
    return id && !id.startsWith("random:") ? m.problems[id] : null;
  }

  // the highest bracket of a random commander deck, struck beside it
  function bracket(layer, seat, x, y) {
    const box = el("div", "bracket", { left: px(x), top: px(y) });
    const b = el("button", "underlined", null, String(seat.bracket ?? 5));
    b.setAttribute("aria-label", `Highest bracket: ${seat.bracket ?? 5}. Change it`);
    b.onclick = () => { seat.bracket = ((seat.bracket ?? 5) % 5) + 1; save(); host.draw(); };
    box.append(el("span", null, null, "up to bracket"), b);
    layer.append(box);
  }

  // one opponent's seat: name, which AI, the deck as a pile; an empty one is a hollow in the steel
  function seatAcross(layer, i, sx, k, one) {
    const seat = m.setup.seats[i];
    const size = one ? 130 : 120, cx = one ? 300 : sx, cy = one ? 52 : 132, tx = one ? 466 : sx + 146, ty = one ? 64 : 136;
    const lean = [1.5, -2, 2.5][k];
    if (!seat.seated) {
      layer.append(word("Empty", sx, 18, "engraved seat-name empty"));
      const hollow = el("button", "hollow", { left: px(cx), top: px(cy), width: px(size), height: px(Math.round(size * 1.4)) }, "+");
      hollow.setAttribute("aria-label", "Seat an AI");
      hollow.onclick = () => { seat.seated = true; save(); host.draw(); };
      layer.append(hollow);
      return;
    }
    layer.append(word(seat.name, sx, one ? 26 : 18, "engraved seat-name" + (one ? " one" : "")));
    const ai = el("div", "ai", { left: px(sx + 2), top: px(one ? 146 : 84) });
    ai.append(el("span", "dim", null, "AI"));
    const profile = el("button", "underlined", null, seat.ai || "Default");
    profile.setAttribute("aria-label", `AI: ${seat.ai}. Change it`);
    profile.onclick = () => {
      const list = m.catalog.ais;
      seat.ai = list[(list.indexOf(seat.ai) + 1) % list.length];
      save(); host.draw();
    };
    ai.append(profile);
    if (!one) {
      const leave = el("button", "leave", null, "×");
      leave.setAttribute("aria-label", "Empty this seat");
      leave.onclick = () => {
        // somebody has to be across the table
        if (m.setup.seats.filter((x) => x.seated).length > 1) { seat.seated = false; save(); host.draw(); }
      };
      ai.append(leave);
    }
    layer.append(ai);
    const d = deckById(seat.deck);
    deckPile(layer, d, cx, cy, size, lean, { label: `${seat.name}'s deck`, onclick: () => openPicker(i) });
    layer.append(word(d ? d.name : randomName(seat.deck), tx, ty, "deck-name" + (one ? " one" : ""), { maxWidth: px(Math.min(one ? 600 : 290, 1430 - tx)) }));
    if (d) {
      layer.append(word(d.yours ? "Your deck" : "Forge's deck", tx + 2, ty + (one ? 50 : 38), "from"));
      pips(layer, d.colors, tx + 2, ty + (one ? 84 : 68), one ? 30 : 26);
    } else if (kindOf().commander) bracket(layer, seat, tx + 2, ty + (one ? 46 : 34));
    const fault = problemOf(seat.deck);
    if (fault) layer.append(word(fault[0], tx + 2, ty + (one ? 126 : 104), "ember", { title: fault[1] }));
  }

  function start() {
    const s = m.setup;
    const faults = [s.you, ...s.seats.slice(0, many() ? 3 : 1).filter((x) => x.seated)].map((x) => problemOf(x.deck)).filter(Boolean);
    if (faults.length) {
      m.status = "Choose decks that can be played here.";
      host.draw();
      return;
    }
    leaveFirst("Leave the game in progress?", () => {
      m.status = "Shuffling…";
      host.draw();
      host.start(s).then(() => { m.status = ""; }).catch((e) => { m.status = String(e); host.draw(); });
    });
  }

  // ---- the deck picker ----------------------------------------------------------------------------------------

  // the decks to build: every deck of yours and Forge's, and new ones
  function openDecks() {
    m.pick = { who: -1, edit: true, tab: "yours", q: "", picked: null, scroll: 0 };
    m.screen = "picker";
    host.draw();
  }

  // a deck from the builder is tried: the setup table, with it as yours
  function tryDeck(id, kind, format) {
    const s = m.setup;
    const commander = kind !== "duel" && kind !== "ffa";
    if (commander) s.kind = kind;
    else {
      if (!["duel", "ffa"].includes(s.kind)) s.kind = "duel";
      if (format && format !== "Any") s.format = format;
    }
    s.you.deck = id;
    fitDecks();
    s.you.deck = id;
    save();
    host.invoke("catalog").then((c) => { m.catalog = c; refresh(); host.draw(); }).catch(() => {});
    m.status = "";
    openSetup();
  }

  function openPicker(who) {
    const seat = who < 0 ? m.setup.you : m.setup.seats[who];
    const d = deckById(seat.deck);
    m.pick = { who, tab: seat.deck.startsWith("random:") ? "random" : d?.yours ? "yours" : "forge", q: "", picked: seat.deck, bracket: seat.bracket ?? 5, scroll: 0 };
    m.screen = "picker";
    host.draw();
  }

  function pickerSeat() {
    return m.pick.who < 0 ? m.setup.you : m.setup.seats[m.pick.who];
  }

  function choose() {
    if (m.pick.edit) {
      const id = m.pick.picked;
      if (!id) return;
      m.pick = null;
      window.Decks.open(host, id);
      return;
    }
    const seat = pickerSeat();
    seat.deck = m.pick.picked;
    seat.bracket = m.pick.bracket;
    m.pick = null;
    m.screen = "setup";
    m.status = "";
    save();
    host.draw();
  }

  // the decks of the picker's tab that suit the game, those that can be played first
  // the formats decks are filed under, in this order (src/builder.rs, format_of)
  const FILED = ["Standard", "Pioneer", "Pauper", "Modern", "Legacy", "Vintage", "Historic", "Constructed", "Commander", "Brawl", "Oathbreaker", "Tiny Leaders", "Duel Commander", "Other"];
  const filedAt = (f) => { const i = FILED.indexOf(f); return i < 0 ? FILED.length : i; };
  const NEW_KIND = { Commander: "commander", Brawl: "brawl", Oathbreaker: "oathbreaker", "Tiny Leaders": "tiny", "Duel Commander": "duelcmd" };

  // the decks of the picker's tab that suit the game and the format chosen, grouped by format: each format starts a
  // row of its own (a `null` fills the rest of a row)
  function pickerDecks() {
    const commander = kindOf().commander;
    const q = m.pick.q.trim().toLowerCase();
    const yours = m.pick.tab === "yours";
    return m.catalog.decks.filter((d) => d.yours === yours && (m.pick.edit || (d.commanders.length > 0) === commander)
      && (!q || d.name.toLowerCase().includes(q) || d.commanders.some((c) => c.toLowerCase().includes(q)) || (d.top?.name ?? "").toLowerCase().includes(q)));
  }

  function pickerList() {
    const commander = kindOf().commander;
    if (m.pick.tab === "random") {
      const ids = commander ? ["random:commander", "random:cardbased"] : ["random:colors"];
      return ids.map((id) => ({ id, name: RANDOM_NAMES[id], random: true }));
    }
    const fmt = m.pick.fmt ?? "All";
    const ok = (d) => (!m.pick.edit && m.problems[d.id] ? 1 : 0);
    const list = pickerDecks().filter((d) => fmt === "All" || d.format === fmt)
      .sort((a, b) => filedAt(a.format) - filedAt(b.format) || ok(a) - ok(b) || a.name.localeCompare(b.name));
    const out = [];
    if (m.pick.edit && m.pick.tab === "yours" && !m.pick.q.trim()) {
      // one new deck: its kind is chosen in the builder; it starts as the format chosen here
      const id = NEW_KIND[fmt] ? `new:${NEW_KIND[fmt]}` : `new:duel:${FILED.includes(fmt) && !["Constructed", "Other"].includes(fmt) ? fmt : m.setup?.format && m.setup.format !== "Any" ? m.setup.format : "Modern"}`;
      out.push({ id, name: "New deck", hollow: true, format: list[0]?.format });
    }
    for (const d of list) {
      if (fmt === "All" && out.length && out[out.length - 1] && out[out.length - 1].format !== d.format) while (out.length % 5) out.push(null);
      out.push(d);
    }
    return out;
  }

  const SLOTS = [[64, 0, -3], [294, -14, 2], [524, 6, -1.5], [754, -10, 2.5], [984, 2, -2]];
  const ROW = 320;

  function picker(layer, stage) {
    stage.append(window.Steel(window.Skin.slab()));
    stage.lastChild.classList.add("svg-layer");
    stage.append(el("div", "mveil soft"), layer);
    const seat = pickerSeat();
    const head = el("div", "pick-head", { left: "40px", top: "26px" });
    const kindWord = m.pick.edit ? "to build" : kindOf().commander ? kindOf().name : (m.setup.format === "Any" ? kindOf().name : m.setup.format);
    head.append(el("h2", null, null, m.pick.edit ? "Decks" : m.pick.who < 0 ? "Your deck" : `${seat.name}'s deck`), el("span", "pick-kind", null, kindWord));
    layer.append(head);
    const commander = kindOf().commander;
    const count = (yours) => m.catalog.decks.filter((d) => d.yours === yours && (m.pick.edit || (d.commanders.length > 0) === commander)).length;
    const tabs = el("div", "tabs", { left: "40px", top: "92px" });
    tabs.setAttribute("role", "tablist");
    const tabList = [["yours", "Yours", count(true)], ["forge", "Forge's", count(false)], ["random", "Random", ""]].slice(0, m.pick.edit ? 2 : 3);
    for (const [id, name, n] of tabList) {
      const t = el("button", "tab" + (m.pick.tab === id ? " on" : ""), null, name);
      t.setAttribute("role", "tab");
      t.setAttribute("aria-selected", m.pick.tab === id);
      if (n !== "") t.append(el("span", "tab-n", null, String(n)));
      t.onclick = () => { m.pick.tab = id; m.pick.scroll = 0; host.draw(); };
      tabs.append(t);
    }
    layer.append(tabs);
    // the formats the decks of this tab are filed under: one chosen shows only its decks
    if (m.pick.tab !== "random") {
      const have = [...new Set(pickerDecks().map((d) => d.format).filter(Boolean))].sort((a, b) => filedAt(a) - filedAt(b));
      if ((m.pick.fmt ?? "All") !== "All" && !have.includes(m.pick.fmt)) m.pick.fmt = "All";
      const row = el("div", "pick-formats", { left: "400px", top: "100px" });
      row.setAttribute("role", "radiogroup");
      row.setAttribute("aria-label", "Format");
      for (const f of ["All", ...have]) {
        const on = (m.pick.fmt ?? "All") === f;
        const b = el("button", "format" + (on ? " on" : ""), null, f);
        b.setAttribute("role", "radio");
        b.setAttribute("aria-checked", on);
        b.onclick = () => { m.pick.fmt = f; m.pick.scroll = 0; host.draw(); };
        row.append(b);
      }
      layer.append(row);
    }
    if (m.pick.tab !== "random") {
      const find = el("div", "pick-find", { left: "1010px", top: "30px" });
      find.insertAdjacentHTML("beforeend", `<svg width="34" height="34" viewBox="0 0 34 34" aria-hidden="true"><circle cx="14" cy="14" r="10" fill="none" stroke-width="3.5"></circle><path d="M22 22l9 9" stroke-width="4.5" stroke-linecap="round"></path></svg>`);
      const input = el("input", "find");
      input.setAttribute("aria-label", "Find a deck or commander");
      input.value = m.pick.q;
      // the list is laid out again once typing pauses, so that no key is lost to a new field
      input.oninput = () => {
        m.pick.q = input.value;
        m.pick.scroll = 0;
        clearTimeout(typing);
        typing = setTimeout(() => { refocus = true; host.draw(); }, 300);
      };
      find.append(input);
      layer.append(find);
      if (refocus) { refocus = false; setTimeout(() => { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }, 0); }
    }
    const list = pickerList();
    // only the rows in sight are laid out: Forge has more than a thousand decks
    const box = el("div", "pick-box", { left: "0px", top: "150px", width: px(W), height: "740px" });
    const inner = el("div", "pick-inner", { height: px(Math.ceil(list.length / 5) * ROW + 40) });
    box.append(inner);
    const lay = () => {
      inner.replaceChildren();
      const first = Math.max(0, Math.floor(box.scrollTop / ROW) - 1);
      const last = Math.min(Math.ceil(list.length / 5), first + 4);
      for (let row = first; row < last; row++) {
        for (let col = 0; col < 5; col++) {
          const d = list[row * 5 + col];
          if (d === undefined) break;
          if (d === null) continue;
          const [x, dy, t] = SLOTS[col];
          const y = 30 + row * ROW + dy;
          const on = d.id === m.pick.picked;
          const bad = m.pick.edit ? null : m.problems[d.id];
          if (d.hollow) {
            const hollow = el("button", "hollow" + (on ? " on" : ""), { left: px(x), top: px(y), width: "130px", height: "182px", transform: `rotate(${t}deg)` }, "+");
            hollow.setAttribute("aria-label", d.name);
            hollow.onclick = () => { m.pick.picked = d.id; m.pick.scroll = box.scrollTop; host.draw(); };
            hollow.ondblclick = () => { m.pick.picked = d.id; choose(); };
            inner.append(hollow);
            inner.append(el("div", "pick-label" + (on ? " on" : ""), { left: px(x - 45), top: px(y + 204) }, d.name));
            continue;
          }
          deckPile(inner, d.random ? null : d, x, y, 130, t, {
            look: on ? "target" : bad ? "dim" : undefined, on, label: d.name,
            onclick: () => { m.pick.picked = d.id; m.pick.scroll = box.scrollTop; host.draw(); },
            ondblclick: () => { m.pick.picked = d.id; choose(); },
          });
          inner.append(el("div", "pick-label" + (on ? " on" : ""), { left: px(x - 45), top: px(y + 204) }, d.name));
          if (bad) inner.append(el("div", "pick-fault", { left: px(x - 45), top: px(y + 240) }, bad[0]));
          else if (d.colors) pips(inner, d.colors, x + 65 - (d.colors.length * 34 - 8) / 2, y + 244, 26);
          if ((m.pick.fmt ?? "All") === "All" && d.format) inner.append(el("div", "pick-format", { left: px(x - 45), top: px(y + 276) }, d.format));
        }
      }
    };
    box.onscroll = () => { m.pick.scroll = box.scrollTop; lay(); };
    layer.append(box);
    box.scrollTop = m.pick.scroll;
    lay();
    setTimeout(() => { box.scrollTop = m.pick.scroll; lay(); }, 0);
    if (!list.length) layer.append(word(m.pick.q ? `Nothing called ${m.pick.q.trim()}` : "No decks here yet", 64, 200, "dim big-word"));
    if (m.pick.tab === "random" && commander) {
      const sec = el("section", "chance", { left: "650px", top: "196px" });
      sec.setAttribute("aria-label", "Highest bracket");
      sec.append(el("div", "chance-title", null, "Up to bracket"));
      const row = el("div", "chance-row");
      const set = (n) => { m.pick.bracket = Math.max(1, Math.min(5, n)); host.draw(); };
      const lower = el("button", "step-button", null, "−");
      lower.setAttribute("aria-label", "One lower");
      lower.onclick = () => set(m.pick.bracket - 1);
      const higher = el("button", "step-button", null, "+");
      higher.setAttribute("aria-label", "One higher");
      higher.onclick = () => set(m.pick.bracket + 1);
      row.append(lower, el("div", "chance-n", null, String(m.pick.bracket)), higher);
      sec.append(row);
      layer.append(sec);
    }
    layer.append(billet(m.pick.edit ? "Build" : "Choose", 1168, 706, 268, 60, choose));
    // a deck of yours can be deleted from the Decks screen: "Delete" and "Close" share the place of "Close"
    const mine = m.pick.edit && deckById(m.pick.picked)?.yours ? deckById(m.pick.picked) : null;
    if (mine) {
      layer.append(button("Delete", 1168, 836, "underlined", () => ask(`Delete ${mine.name}?`, "Delete", "Keep", () => deleteDeck(mine)), { width: "134px", textAlign: "center" }));
      layer.append(button("Close", 1302, 836, "underlined", closePicker, { width: "134px", textAlign: "center" }));
    } else layer.append(button("Close", 1168, 836, "underlined", closePicker, { width: "268px", textAlign: "center" }));
  }

  // a deck of yours goes to the Trash; the seats that had it get another, as when a deck is missing
  function deleteDeck(d) {
    host.invoke("deck_delete", { id: d.id }).then((r) => {
      m.catalog = { ...m.catalog, decks: r.catalog.decks };
      m.pick.picked = null;
      m.status = "";
      if (m.setup) { fitDecks(); save(); }
      refresh();
      host.draw();
    }).catch((e) => { m.status = String(e); refreshDecks(); });
  }
  let refocus = false;
  let typing = 0;

  function closePicker() {
    m.screen = m.pick?.edit ? "main" : "setup";
    m.pick = null;
    host.draw();
  }

  // ---- settings and credits -----------------------------------------------------------------------------------

  function credits(layer, stage) {
    stage.append(window.Steel(window.Skin.slab()));
    stage.lastChild.classList.add("svg-layer");
    stage.append(layer);
    layer.append(el("h2", "engraved screen-title", { left: "40px", top: "36px" }, "Credits"));
    const text = el("div", "credits-text", { left: "60px", top: "150px" });
    for (const p of [
      "RustyForge plays by the rules of Forge (forge.card-forum.com, GPL 3.0), which it follows card by card. It is free software under the GNU General Public License 3.0 or later.",
      "Fonts: Grenze by the Grenze Project Authors and Grenze Gotisch by the Grenze Gotisch Project Authors (Omnibus-Type), and Mana by Andrew Gioia, all under the SIL Open Font License 1.1, whose texts are beside the fonts. The NOTICE file that comes with RustyForge lists them.",
      "Card pictures come from Scryfall. The mana symbols, card names and card pictures are copyright Wizards of the Coast.",
      "Magic: The Gathering is a trademark of Wizards of the Coast. RustyForge is not made or endorsed by Wizards of the Coast.",
    ]) text.append(el("p", null, null, p));
    layer.append(text);
    layer.append(button("Back", 24, 838, "corner", () => { m.screen = "main"; host.draw(); }));
  }

  // the decks, read again (what the settings say about which are listed) and what is wrong with them
  function refreshDecks() {
    host.invoke("catalog").then((c) => { m.catalog = c; refresh(); host.draw(); }).catch(() => {});
  }

  // ---- drawing and keys ---------------------------------------------------------------------------------------

  function draw(stage, h) {
    host = h;
    stage.replaceChildren();
    const layer = el("div", "layer menus");
    if (m.loading && !m.catalog && m.screen !== "main" && m.screen !== "credits") {
      stage.append(layer);
      layer.append(word("Loading the cards…", 60, 400, "dim big-word"));
      return;
    }
    if (m.screen === "decks") { window.Decks.draw(stage, host); return; }
    if (m.screen === "limited") {
      window.Limited.draw(stage, host);
      if (m.ask) { const over = el("div", "layer menus"); stage.append(over); askPanel(over); }
      return;
    }
    if (m.screen === "setup" && m.setup) setupTable(layer, stage);
    else if (m.screen === "picker" && m.pick) picker(layer, stage);
    else if (m.screen.startsWith("settings") && m.settings) window.Settings.draw(layer, stage, api);
    else if (m.screen === "credits") credits(layer, stage);
    else { m.screen = "main"; mainMenu(layer, stage); }
    if (m.ask) askPanel(layer);
  }

  // Enter starts (or chooses), Escape goes back
  function key(e) {
    if (m.ask) {
      if (e.key === "Escape") { m.ask = null; host.draw(); }
      else if (e.key === "Enter") { const a = m.ask; m.ask = null; a.go(); }
      return true;
    }
    if (m.screen === "decks") return window.Decks.key(e);
    if (m.screen === "limited") return window.Limited.key(e);
    if (window.Settings.rebinding?.() && m.screen.startsWith("settings")) return window.Settings.key(e);
    if (e.key === "Escape") {
      if (m.more) m.more = false;
      else if (m.screen === "settings-playing" || m.screen === "settings-table") m.screen = "settings";
      else if (m.screen === "picker") { closePicker(); return true; }
      else if (m.screen === "main") { if (inGame()) { host.back(); return true; } }
      else m.screen = "main";
      host.draw();
      return true;
    }
    if (e.key === "Enter") {
      if (e.target?.tagName === "INPUT" && m.screen.startsWith("settings")) return false;
      if (m.screen === "setup") start();
      else if (m.screen === "picker") choose();
      else if (m.screen === "main") { if (inGame()) host.back(); else leaveFirst("", openSetup); }
      return true;
    }
    return false;
  }

  // the builder with a deck, by its id
  const build = (id) => window.Decks.open(host, id);

  // what the settings screens use of the menus
  const api = { word, button, el, px, along, state: m, get host() { return host; }, refreshDecks, refresh };
  // a newer version was downloaded: its number
  const updated = (version) => { m.update = version; host?.draw(); };

  return { draw, key, load, updated, ask, state: m, openSetup, tryDeck, build, host: () => host, limited: () => window.Limited.open(host) };
})();
