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
    // the key for Claude works (`claude_ready`): only then is there anything of it on the screens
    claude: false,
    // the version that was downloaded and waits for a restart, if any
    update: null,
    // where the look for a newer version is (update.js `doing`)
    updating: null,
    // the screen of online play: the code that is typed, why a join failed, whether one is on its way (`join`,
    // `host`), the table that can be gone back to
    online: { code: "", address: "", error: "", busy: null, attempt: 0, saved: null },
    // the room this window is in, if any: `{ host, code, table, view (the room's state), verdict, comp (the host's
    // computers: AI and deck by seat) }`; the setup the player had before it is kept and comes back after it
    room: null,
    keptSetup: null,
  };
  let host = null;

  // ---- data ---------------------------------------------------------------------------------------------------

  const kindOf = () => m.catalog?.kinds.find((k) => k.key === m.setup?.kind) ?? { key: "duel", name: "One on one", commander: false, opponents: 1 };
  const many = () => KINDS_MANY.includes(m.setup?.kind);
  const deckById = (id) => m.catalog?.decks.find((d) => d.id === id);

  function save() {
    // what a room chooses is the room's, not the player's last setup
    if (m.setup && !m.room) host.invoke("save_setup", { setup: m.setup }).catch(() => {});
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
  function fitSeat(seat) {
    const commander = kindOf().commander;
    const d = deckById(seat.deck);
    const random = seat.deck.startsWith("random:");
    if (random) {
      if (!commander) seat.deck = "random:colors";
      else if (seat.deck === "random:colors") seat.deck = "random:commander";
    } else if (!d || (d.commanders.length > 0) !== commander) {
      seat.deck = commander ? "random:commander" : "random:colors";
    }
  }

  function fitDecks() {
    for (const seat of [m.setup.you, ...m.setup.seats]) fitSeat(seat);
  }

  // asked again until it is so: the key may still be on its way to being tried
  function askClaude() {
    if (m.claude) return;
    host.invoke("claude_ready").then((yes) => { if (yes && !m.claude) { m.claude = true; host.draw(); } }).catch(() => {});
  }

  function load(h) {
    host = h;
    askClaude();
    host.invoke("update_ready").then((v) => { m.update = v; host.draw(); }).catch(() => {});
    host.invoke("update_status").then((s) => { m.updating = s; host.draw(); }).catch(() => {});
    host.invoke("catalog").then((c) => {
      m.catalog = c;
      m.settings = c.settings;
      if (window.Skins.want(c.settings.skin)) return;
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
    // a long word is set smaller, not wider than its place
    let f = window.Skin.fit(text, size);
    while (f.w > w && size > 16) f = window.Skin.fit(text, --size);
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
    layer.append(el("div", "pile", { left: px(x + 8), top: px(y + 10), width: px(size), height: px(h), transform: `rotate(${window.Table.turned(turn + 2)}deg)` }));
    if (!d || !d.top) {
      layer.append(el("div", "unknown", { left: px(x), top: px(y), width: px(size), height: px(h), lineHeight: px(h), fontSize: px(Math.round(size * 0.62)), transform: `rotate(${window.Table.turned(turn)}deg)` }, "?"));
    } else {
      const ctx = { layer, lit: new Map(), at: new Map(), picture: host.picture };
      window.Table.card({ ...d.top, id: undefined }, size, { x, y, turn, upright: true, bare: true, look: o.look }, ctx);
    }
    const spot = el("button", "deck-spot" + (o.on ? " on" : "") + (o.still ? " still" : ""), { left: px(x), top: px(y), width: px(size), height: px(h), transform: `rotate(${window.Table.turned(turn)}deg)` });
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
  function askPanel(layer, a = m.ask, done = () => { m.ask = null; }) {
    layer.append(el("div", "mveil"));
    layer.append(word(a.text, 420, 330, "ask-line" + (a.text.length > 28 ? " long" : "")));
    layer.append(billet(a.yes, 586, 430, 268, 56, () => { done(); a.go(); }));
    layer.append(button(a.no, 586, 584, "underlined", () => { done(); a.nogo?.(); host.draw(); }, { width: "268px", textAlign: "center" }));
  }

  // a question over the table, which is not drawn here: `go` runs on yes, and `done` before it, on either answer
  function questionLayer(a, done) {
    // over the cards and arrows of the table too
    const layer = el("div", "layer menus", { zIndex: 5500 });
    askPanel(layer, a, done);
    return layer;
  }

  // the game that is being played, if there is one, and not over
  const inGame = () => host.ui.board && !host.ui.over;

  // the same question for another screen: `go` runs on yes
  const ask = (text, yes, no, go) => { m.ask = { text, yes, no, go }; host.draw(); };

  // whether the window is in a draft or sealed event with friends that has begun
  const inTour = () => !!m.room?.view?.tour?.started;
  const inEvent = () => !!m.room?.view?.limited?.started || inTour();
  // back to the rounds of a tournament, from anywhere in the menus
  function showTour() {
    m.screen = "setup";
    host.draw();
  }

  function leaveFirst(text, go) {
    // who only organises a tournament loses nothing by going, and can come back
    if (m.room?.view?.tour && m.room.view.you == null) { quitRoom(); return go(); }
    // a game in a room is a forfeit, and a host who leaves closes the table for everybody
    const online = !!m.room && (inGame() || inEvent() || m.room.view?.phase === "between");
    if (!online && !inGame()) return go();
    if (online) {
      // a server's table stays when its owner leaves it
      const closing = m.room.host && !m.room.view?.server;
      m.ask = { text: window.Online.leaveText(closing, inEvent()), yes: closing ? "Close it" : "Leave it", no: "Stay", go: () => { quitRoom(); go(); } };
    } else m.ask = { text, yes: "Leave it", no: "Stay", go };
    host.draw();
  }

  // ---- the main menu ------------------------------------------------------------------------------------------

  // the crack runs uphill; the forge's heat comes up it from the left and pours out as the billet
  const C = window.Skin.lines.flat([[-20, 650], [100, 632], [190, 642], [300, 612], [420, 606], [530, 584], [650, 588], [770, 562], [890, 566], [1010, 540], [1130, 544], [1250, 518], [1460, 506]]);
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
    const items = [["Decks", true, 262, openDecks], ["Puzzles", true, 430, openPuzzles], ["Draft and Sealed", true, 628, () => (inTour() ? showTour() : inEvent() ? window.Limited.follow(host) : window.Limited.open(host))], ["Online with friends", true, 1022, () => (inTour() ? showTour() : inEvent() ? window.Limited.follow(host) : leaveFirst("Leave the game in progress?", openOnline))]];
    for (const [name, live, x, go] of items) {
      const b = button(name, x, crackAt(x) + (live ? 12 : 22), live ? "item" : "item later", go);
      b.disabled = !live;
      layer.append(b);
    }
    layer.append(button("Quit", 24, 838, "corner", () => leaveFirst("Leave the game and quit?", () => host.invoke("quit"))));
    layer.append(button("Settings", 104, 838, "corner", () => { m.screen = "settings"; host.draw(); }));
    layer.append(button("Credits", 228, 838, "corner dim", () => { m.screen = "credits"; host.draw(); }));
    if (m.status) layer.append(word(m.status, 260, 846, "ember small"));
    const ready = window.Update.line(m.update);
    if (ready) {
      const bar = el("div", "update", { left: "700px", top: "838px" });
      const go = el("button", "mbutton underlined", null, "Restart");
      go.onclick = () => leaveFirst("Leave the game and restart?", () => host.invoke("update_restart").catch((e) => { m.status = String(e); host.draw(); }));
      bar.append(el("span", "mword ember small", null, ready), go);
      layer.append(bar);
    }
    // the version that runs, and what the look for a newer one is doing, against the right edge
    layer.append(word(window.Update.corner(m.catalog?.version, m.updating), 0, 848, "dim small", { right: "40px", left: "auto", textAlign: "right" }));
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
    if (host.mayConcede()) {
      // on the line of "Back to the game", which is as wide as the skin's letters make it
      const give = button("Concede", 0, 410, "underlined concede", () => ask("Concede the game?", "Concede", "Stay", () => { host.back(); host.concede(); }));
      layer.append(give);
      const back = go.querySelector(".back-word");
      give.style.left = px(866 + back.offsetLeft + back.offsetWidth + 36);
    }
    const leader = [...(me.command ?? []), ...(me.battlefield ?? [])].find((c) => c.commander && c.name);
    if (leader) {
      const ctx = { layer, lit: new Map(), at: new Map(), picture: host.picture };
      const e = window.Table.card({ ...leader, id: undefined, tapped: false }, 104, { x: 1146, y: 236, turn: 4, upright: true, bare: true }, ctx);
      e.style.pointerEvents = "none";
    }
  }

  function openPuzzles() {
    window.Puzzles.open();
    m.screen = "puzzles";
    host.draw();
  }

  // ---- the setup table ----------------------------------------------------------------------------------------

  function openSetup() {
    m.screen = "setup";
    m.more = false;
    host.draw();
  }

  // the crack: the game is chosen along it, and it burns up to the chosen kind
  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5];
  const lines = window.Skin.lines;
  const [LEVEL, SLOPE] = lines.crack(418, 0.07, 1440);
  const crackY = (x) => LEVEL - x * SLOPE;
  const alongWith = (crack) => (from, to) => {
    const at = [from];
    for (let x = 90 * Math.ceil((from + 1) / 90); x < to; x += 90) at.push(x);
    at.push(to);
    return at.map((x) => [x, crack(x) + (x % 90 === 0 ? lines.jag(JAG[(((x / 90) % 10) + 10) % 10]) : 0)]);
  };
  const along = alongWith(crackY);
  function fork(pts, x) {
    return pts.map(([a, y]) => [lines.jag(a - pts[0][0]) + x, y > 0 ? (y * (crackY(x) + 2)) / pts[0][1] : y]);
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
    const R = m.room;
    // a room that has not said how it is yet
    if (R && !R.view) {
      stage.append(window.Steel(window.Skin.slab()));
      stage.lastChild.classList.add("svg-layer");
      stage.append(layer);
      layer.append(word(R.host ? "Opening" : "Joining", 60, 400, "engraved busy"));
      layer.append(button("Leave", 24, 838, "corner", leaveRoom));
      return;
    }
    const view = R?.view;
    if (view?.tour) {
      if (view.tour.started) window.Tour.draw(stage, host, tourParts());
      else window.Tour.lobby(stage, layer, tourParts());
      return;
    }
    // an event that has begun has its own screens
    if (view?.limited?.started) { stage.append(layer); setTimeout(() => window.Limited.follow(host)); return; }
    if (view?.limited) { draftRoom(layer, stage); return; }
    const between = view?.phase === "between";
    // the host picks the game while the table is not playing; everybody else only reads it
    const control = !R || (R.host && !between);
    const s = m.setup;
    const kind = kindOf();
    const across = R ? view.seats.map((seat, i) => ({ seat, i })).filter((x) => x.i !== view.you) : [];
    const multi = R ? view.seats.length > 2 : many();
    const persons = R ? window.Online.persons(view) : 0;
    // the game types struck along the crack, the chosen one big
    const kinds = el("div", "kinds", { left: "22px", top: px(Math.round(crackY(22) + 6)) });
    let kx = 22;
    let hot = 300;
    m.catalog.kinds.forEach((k, i) => {
      const on = k.key === s.kind;
      if (!control && !on) return;
      const b = el("button", "kind" + (on ? " on" : ""), { marginLeft: i === 2 && control ? "26px" : "0px" }, k.name);
      b.setAttribute("aria-pressed", on);
      if (!control) b.disabled = true;
      else if (R) {
        // a kind with fewer seats than there are people cannot be chosen
        if (!window.Online.fits(k, persons)) { b.disabled = true; b.classList.add("dim"); }
        else b.onclick = () => roomDo("room_kind", { kind: k.key });
      } else b.onclick = () => { s.kind = k.key; fitDecks(); save(); refresh(); host.draw(); };
      kinds.append(b);
      const gap = i === 2 && control ? 26 : 0;
      const w = k.name.length * (on ? 21 : 9.4) + 8;
      if (on) hot = kx + gap + w;
      kx += w + 22 + gap;
    });
    // Planechase goes with any of them, like Forge's variant: on or off
    if (control || s.planechase) {
      const b = el("button", "kind variant" + (s.planechase ? " armed" : ""), { position: "absolute", left: "1210px", top: px(Math.round(crackY(1210) + 54)) }, "Planechase");
      b.setAttribute("aria-pressed", !!s.planechase);
      if (!control) b.disabled = true;
      else if (R) b.onclick = () => roomDo("room_planechase", { on: !s.planechase });
      else b.onclick = () => { s.planechase = !s.planechase; save(); refresh(); host.draw(); };
      // a deck with cards that planeswalk or roll the planar die does nothing of it without Planechase
      if (!s.planechase && needsPlanechase()) {
        const mark = el("span", "walk-mark");
        mark.title = "Cards that planeswalk need Planechase";
        mark.insertAdjacentHTML("beforeend", window.Skin.planeIcon(22));
        b.append(mark);
      }
      layer.append(b);
      // one planar deck for the whole table (CR 901.15), or one for each player
      if (s.planechase) {
        const c = el("button", "kind variant" + (s.communal ? " armed" : ""), { position: "absolute", left: "1210px", top: px(Math.round(crackY(1210) + 98)) }, "One deck");
        c.setAttribute("aria-pressed", !!s.communal);
        c.setAttribute("aria-label", "One planar deck for the whole table");
        if (!control) c.disabled = true;
        else if (R) c.onclick = () => roomDo("room_communal", { on: !s.communal });
        else c.onclick = () => { s.communal = !s.communal; save(); host.draw(); };
        layer.append(c);
      }
    }
    const occupied = (seat) => seat && (seat.who === "person" || seat.who === "computer");
    const seated = (k) => (R ? occupied(across[k]?.seat) : s.seats[k].seated);
    const plates = multi ? [
      { pts: [[-20, -20], ...LEFT.slice().reverse(), ...along(-20, F1).reverse()], shade: seated(0) ? 0.26 : 0.5 },
      { pts: [...LEFT, ...RIGHT.slice().reverse(), ...along(F1, F2).reverse()], shade: seated(1) ? 0.1 : 0.5 },
      { pts: [...RIGHT, [1460, -24], ...along(F2, 1460).reverse()], shade: seated(2) ? 0.34 : 0.5 },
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
      const row = el("div", "formats", { left: "26px", top: px(Math.round(crackY(26) + 56)) });
      const names = control ? ["Any", ...m.catalog.formats.main] : [s.format];
      const shownMore = m.catalog.formats.more.includes(s.format);
      if (shownMore && control) names.push(s.format);
      for (const name of names) {
        const b = el("button", "format" + (name === s.format ? " on" : ""), null, name);
        b.setAttribute("aria-pressed", name === s.format);
        if (!control) b.disabled = true;
        else if (R) b.onclick = () => { m.more = false; roomDo("room_format", { format: name }); };
        else b.onclick = () => { s.format = name; m.more = false; save(); refresh(); host.draw(); };
        row.append(b);
      }
      if (control && m.catalog.formats.more.length) {
        const more = el("button", "format more", null, "more…");
        more.onclick = () => { m.more = !m.more; host.draw(); };
        row.append(more);
      }
      layer.append(row);
      if (m.more && control) {
        const list = el("div", "more-list", { left: "760px", top: "520px" });
        for (const name of m.catalog.formats.more) {
          const b = el("button", "format" + (name === s.format ? " on" : ""), null, name);
          b.onclick = () => { m.more = false; if (R) roomDo("room_format", { format: name }); else { s.format = name; save(); refresh(); host.draw(); } };
          list.append(b);
        }
        layer.append(list);
      }
    }
    // the opponents across the crack
    if (R) {
      const xs = [26, 486, 1036];
      across.forEach(({ seat, i }, k) => roomSeat(layer, seat, i, xs[k], k, !multi));
    } else {
      const seats = multi ? [[0, 26], [1, 486], [2, 1036]] : [[0, 26]];
      seats.forEach(([i, sx], k) => seatAcross(layer, i, sx, k, !multi));
    }
    // you, below, where your life will be
    layer.append(el("div", "engraved you-name", { left: "22px", top: "510px" }, "You"));
    const mineFace = window.Avatar.node(m.settings?.avatar, 64, 28, 748);
    if (mineFace) layer.append(mineFace);
    const mine = s.you.deck;
    const d = deckById(mine);
    const me = R ? view.seats[view.you] : null;
    // between two games of a match the deck stays; only its sideboard may come into it
    deckPile(layer, d, 330, 528, 180, -2, { label: "Your deck", onclick: between ? null : () => openPicker(-1), still: between });
    if (me?.ready) layer.append(el("div", "edge", { left: "330px", top: "528px", width: "180px", height: "252px", transform: `rotate(${window.Table.turned(-2)}deg)` }));
    if (s.planechase && (!R || (!between && (!me?.ready || R.host)))) planeButton(layer, -1, 336, 792);
    if (between) studs(layer, 150, 708, 24, 36, view, view.you);
    const name = d ? d.name : randomName(mine);
    // in a room the code lies beside it: a long name is written smaller
    const fits = R ? Math.min(54, Math.max(30, Math.floor(390 / (name.length * 0.47)))) : 54;
    const said = word(name, 560, (R ? 552 : 540) + Math.round((54 - fits) / 2), "deck-name big", R ? { maxWidth: "392px", fontSize: px(fits) } : {});
    layer.append(R ? fitted(said) : said);
    if (d) {
      if (!R) layer.append(word(d.yours ? "Your deck" : "Forge's deck", 564, 610, "from"));
      pips(layer, d.colors, 564, R ? 618 : 650, 36);
    } else if (kind.commander) bracket(layer, s.you, 566, 610);
    const fault = problemOf(mine) ?? (R && R.verdict && !R.verdict.ok ? [R.verdict.short ?? "Not fit", R.verdict.long ?? ""] : null);
    if (R) {
      if (!me?.ready || (R.host && !between)) {
        if (!between) layer.append(button("Change deck", 558, 668, "underlined", () => openPicker(-1)));
        else if (view.sideboard) layer.append(button("Sideboard", 558, 668, "underlined", () => window.Side.open(host)));
      }
      if (fault) layer.append(word(fault[0], 562, 722, "ember", { title: fault[1] }));
      roomControls(layer, R, me, fault);
      layer.append(button(R.closes ? "Close the table" : "Leave", 24, 838, "corner", () => leaveAsk()));
    } else {
      if (fault) layer.append(word(fault[0], 564, 708, "ember", { title: fault[1] }));
      layer.append(billet("Start", 1168, 706, 268, 66, start));
      const opponents = s.seats.slice(0, many() ? 3 : 1);
      if (m.claude && window.Lists.atSetup(opponents)) listsWord(layer, s.open_lists, () => { s.open_lists = !s.open_lists; save(); host.draw(); });
      layer.append(button(MATCH[s.games] ?? "One game", 1168, 836, "underlined match", () => {
        s.games = s.games === 1 ? 3 : s.games === 3 ? 5 : 1; save(); host.draw();
      }, { width: "268px", textAlign: "center" }));
      layer.append(button("Back", 24, 838, "corner", () => { m.screen = "main"; host.draw(); }));
    }
    if (m.status) layer.append(word(m.status, 560, 760, "ember small wrap"));
  }

  // public or private decklists, left of the number of games, while Claude sits at the table
  const listsName = (open) => (open ? "Public decklists" : "Private decklists");
  function listsWord(layer, open, change) {
    layer.append(button(listsName(open), 880, 836, "underlined match", change, { width: "268px", textAlign: "center" }));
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
    if (!seat.seated) {
      layer.append(word("Empty", sx, 18, "engraved seat-name empty"));
      const hollow = el("button", "hollow", { left: px(one ? 300 : sx), top: px(one ? 52 : 132), width: px(one ? 130 : 120), height: px(Math.round((one ? 130 : 120) * 1.4)) }, "+");
      hollow.setAttribute("aria-label", "Seat an AI");
      hollow.onclick = () => { seat.seated = true; save(); host.draw(); };
      layer.append(hollow);
      return;
    }
    computerSeat(layer, seat, sx, k, one, {
      typed: () => save(),
      pick: () => openPicker(i),
      // somebody has to be across the table
      leave: !one && { text: "×", label: "Empty this seat", go: () => { if (m.setup.seats.filter((x) => x.seated).length > 1) { seat.seated = false; save(); host.draw(); } } },
    });
  }

  // a computer's seat: name, which AI, its deck as a pile with what is known of it; `o.pick` chooses the deck and
  // `o.leave` is what empties the seat
  function computerSeat(layer, seat, sx, k, one, o) {
    const size = one ? 130 : 120, cx = one ? 300 : sx, cy = one ? 52 : 132, tx = one ? 466 : sx + 146, ty = one ? 64 : 136;
    const lean = [1.5, -2, 2.5][k];
    const face = o.avatar !== undefined ? o.avatar : seat.avatar;
    if (face === undefined || face === "") ensureAvatar(seat, o);
    const nx = seatAvatar(layer, face, sx, one ? 26 : 18, one);
    layer.append(nameWord(seat.name, nx, one ? 26 : 18, one, "engraved seat-name", sx));
    // who plays the seat, where there is a choice, and beside it what empties it
    const typed = m.claude && o.typed;
    if (o.leave || typed) {
      const ai = el("div", "ai", { left: px(sx + 2), top: px(one ? 146 : 84) });
      if (typed) {
        const claude = seat.ai === window.Lists.CLAUDE;
        const b = el("button", "underlined", o.leave ? { marginRight: "14px" } : null, claude ? "Claude" : "Computer");
        b.setAttribute("aria-label", `${seat.name} is played by ${claude ? "Claude" : "the computer"}. Change it`);
        b.onclick = () => { seat.ai = claude ? "Default" : window.Lists.CLAUDE; o.typed(); host.draw(); };
        ai.append(b);
      }
      if (o.leave) {
        const leave = el("button", o.leave.text === "×" ? "leave" : "underlined", null, o.leave.text);
        leave.setAttribute("aria-label", o.leave.label);
        leave.onclick = o.leave.go;
        ai.append(leave);
      }
      layer.append(ai);
    }
    const d = deckById(seat.deck);
    deckPile(layer, d, cx, cy, size, lean, { label: `${seat.name}'s deck`, onclick: o.pick });
    // the planes of its planar deck, for a seat of this window's table
    if (m.setup.planechase && !m.setup.communal && o.planes !== false && !m.room) planeButton(layer, m.setup.seats.indexOf(seat), cx, cy + Math.round(size * 1.4) + 12);
    layer.append(fitted(word(d ? d.name : randomName(seat.deck), tx, ty, "deck-name" + (one ? " one" : ""), { maxWidth: px(Math.min(one ? 600 : 290, 1430 - tx)) })));
    if (d) {
      layer.append(word(d.yours ? "Your deck" : "Forge's deck", tx + 2, ty + (one ? 50 : 38), "from"));
      pips(layer, d.colors, tx + 2, ty + (one ? 84 : 68), one ? 30 : 26);
    } else if (kindOf().commander) bracket(layer, seat, tx + 2, ty + (one ? 46 : 34));
    const fault = problemOf(seat.deck);
    if (fault) layer.append(word(fault[0], tx + 2, ty + (one ? 126 : 104), "ember", { title: fault[1] }));
  }

  // ---- the planes of the planar decks -------------------------------------------------------------------------

  // whether a deck at this table has cards that planeswalk or roll the planar die
  function needsPlanechase() {
    const s = m.setup;
    const seats = m.room ? [s.you] : [s.you, ...s.seats.slice(0, many() ? 3 : 1).filter((x) => x.seated)];
    return seats.some((x) => deckById(x.deck)?.walks);
  }

  // the planes of a seat, struck small beside its deck: what it plays Planechase with
  function planeButton(layer, who, x, y) {
    const seat = seatOf(who);
    const d = deckById(seat.deck);
    const b = el("button", "plane-seat", { left: px(x), top: px(y) });
    b.insertAdjacentHTML("beforeend", window.Skin.planeIcon(64));
    b.append(el("span", "plane-seat-n", null, window.Planes.label(seat.planes, d?.planes ?? 0)));
    b.setAttribute("aria-label", who === -1 && m.setup.communal ? "Planes of the table" : "Planes of its planar deck");
    b.onclick = () => openPlanes(who);
    layer.append(b);
  }

  // how many play: the number that the rules for a planar deck of the table count
  function playersAtTable() {
    if (m.room) return Math.max(2, m.room.view.seats.filter((x) => x.who === "person" || x.who === "computer").length);
    return 1 + (many() ? m.setup.seats.slice(0, 3) : m.setup.seats.slice(0, 1)).filter((x) => x.seated).length;
  }

  function openPlanes(who) {
    const seat = seatOf(who);
    const d = deckById(seat.deck);
    const p = seat.planes ?? {};
    m.planes = {
      who, from: p.from || "random", picked: [...(p.picked ?? [])], deck: d?.plane_names ?? [], kind: "all", scroll: 0,
      players: playersAtTable(), communal: !!m.setup.communal,
      title: m.setup.communal && who === -1 ? "The table" : who === -1 ? "You" : seat.name,
    };
    m.screen = "planes";
    host.draw();
  }

  function choosePlanes() {
    const p = m.planes;
    const kinds = new Map(m.catalog.planes.map((x) => [x.name, x.kind]));
    const names = p.from === "deck" ? p.deck : p.from === "picked" ? p.picked : [];
    if (p.from !== "random" && window.Planes.fault(names, kinds, p.players, p.communal)) return;
    const seat = seatOf(p.who);
    seat.planes = { from: p.from === "picked" && !p.picked.length ? "random" : p.from, picked: p.picked };
    m.planes = null;
    m.screen = "setup";
    m.status = "";
    save();
    if (m.room && p.who === -1) sendDeck();
    host.draw();
  }

  function closePlanes() {
    m.planes = null;
    m.screen = "setup";
    host.draw();
  }

  function planesScreen(layer, stage) {
    window.Planes.draw(layer, stage, {
      catalog: m.catalog.planes ?? [], state: m.planes, picture: host.picture, widgets: { word, button, billet },
      choose: choosePlanes, close: closePlanes, redraw: () => host.draw(),
    });
  }

  // the picture before a seat's name: where the name then starts
  function seatAvatar(layer, card, sx, y, one) {
    const d = one ? 84 : 52;
    const a = window.Avatar.node(card, d, sx, y + (one ? 10 : 4));
    if (!a) return sx;
    layer.append(a);
    return sx + d + 12;
  }

  // a computer that sits at the setup table without a picture gets the art of a card at random, once: it is kept
  const seeking = new WeakSet();
  function ensureAvatar(seat, o) {
    if (o.avatar !== undefined || seeking.has(seat)) return;
    seeking.add(seat);
    host.invoke("random_card").then((name) => { if (name) { seat.avatar = name; save(); host.draw(); } }).catch(() => {});
  }

  // a name that is struck at its size, or smaller if it would run into the next seat; `from` is where the seat starts
  function nameWord(text, x, y, one, cls, from = x) {
    const base = one ? 104 : 64, room = (one ? 700 : 440) - (x - from);
    const size = Math.max(26, Math.min(base, Math.floor(room / (0.74 * Math.max(1, [...text].length)))));
    return word(text, x, y, cls + (one ? " one" : ""), { fontSize: px(size), maxWidth: px(room) });
  }

  // ---- online with friends ------------------------------------------------------------------------------------

  const Online = () => window.Online;

  // what a command of the host's window to its room answers: the room tells everybody, and the window waits for that
  function roomDo(command, args) {
    host.invoke(command, args).catch((e) => { m.status = String(e); host.draw(); });
  }

  // the studs under a name: one for each game that wins the match, lit for each that was won
  function studs(layer, x, y, d, gap, view, seat) {
    const need = Math.floor(view.games / 2) + 1, won = view.wins[seat] ?? 0;
    for (let n = 0; n < need; n++) {
      const st = el("div", "stud wins" + (n < won ? " on" : ""), { left: px(x + n * gap), top: px(y), width: px(d), height: px(d) });
      st.setAttribute("role", "img");
      st.setAttribute("aria-label", `won ${won}`);
      layer.append(st);
    }
  }

  // the code of a table as it is given to others: a friend's code in two halves, a server's address shown short
  const codeShown = (R) => (R.view?.server ? Online().shortAddress(R.code) : Online().written(R.code));
  const codeLabel = (R) => R.view?.serverName || "code";

  // set smaller where a skin's letters are too wide for their place (`Tour.fit`)
  const fitted = (e) => { e.dataset.fit = ""; return e; };
  const codeWord = (R, y) => fitted(word(codeShown(R), 968, y, "room-code", { maxWidth: "448px", overflow: "hidden" }));

  function copyCode() {
    const R = m.room;
    host.invoke("copy_code", { text: R.view.server ? R.code : Online().written(R.code) }).then(() => {
      R.copied = true;
      host.draw();
      setTimeout(() => { R.copied = false; if (m.room === R) host.draw(); }, 1600);
    }).catch((e) => { m.status = String(e); host.draw(); });
  }

  function copyButton(layer, x, y) {
    const b = button(m.room.copied ? "Copied" : "Copy", x, y, "underlined" + (m.room.copied ? " on" : ""), copyCode);
    b.setAttribute("aria-label", "Copy the code");
    layer.append(b);
  }

  // whether the person in this seat may be taken out of it from here: the host of a table of friends, the owner of a
  // server's before the game; at a server's table otherwise only who has been away long enough, by anybody
  function removeButton(layer, seat, i, x, y, label) {
    const R = m.room;
    const free = R.host && (!R.view.server || R.view.phase === "lobby");
    if (!free && !seat.removable) return;
    const b = button("Remove from game", x, y, "underlined slim", () => roomDo(free ? "room_remove" : "room_remove_away", { seat: i }));
    b.setAttribute("aria-label", label);
    layer.append(b);
  }

  // the word of a seat whose person is away; a server says for how long, and the time goes on
  function awayWord(e, seat) {
    const at = m.room.view.sentAt;
    if (seat.away_for != null) window.Tour.running(e, (now) => window.Tour.awayWords(seat, at, now));
    return e;
  }

  // one seat of a room, as the person at this window sees it
  function roomSeat(layer, seat, i, sx, k, one) {
    const R = m.room, view = R.view, between = view.phase === "between";
    const size = one ? 130 : 120, cx = one ? 300 : sx, cy = one ? 52 : 132, tx = one ? 466 : sx + 146, ty = one ? 64 : 136;
    const lean = [1.5, -2, 2.5][k], nameY = one ? 26 : 18;
    const spot = { left: px(cx), top: px(cy), width: px(size), height: px(Math.round(size * 1.4)), transform: `rotate(${window.Table.turned(lean)}deg)` };
    const behind = { ...spot, left: px(cx + 8), top: px(cy + 10), transform: `rotate(${window.Table.turned(lean + 2)}deg)` };
    const kind = Online().seatKind(seat, R.host);
    const nobody = seat.who === "nobody", open = seat.who === "open";
    if (seat.who === "computer" && R.host) {
      const c = R.comp[i];
      if (c) {
        computerSeat(layer, c, sx, k, one, {
          pick: () => openPicker("r" + i),
          avatar: seat.avatar ?? "",
          changed: () => pushComputer(i),
          // a server's table has no way to Claude
          typed: !view.server && !view.limited ? () => pushComputer(i) : null,
          leave: { text: "Open the seat", label: `Open the seat of ${seat.name}`, go: () => roomDo("room_seat", seatArgs(i, "open")) },
        });
        return;
      }
    }
    const title = open ? "Open" : nobody ? "Nobody" : seat.name;
    const nx = open || nobody ? sx : seatAvatar(layer, seat.avatar, sx, nameY, one);
    layer.append(nameWord(title, nx, nameY, one, "engraved seat-name" + (open || nobody || seat.away ? " empty" : ""), sx));
    if (between && !open && !nobody) studs(layer, sx + 4, nameY + (one ? 104 : 64) + 6, 20, 30, view, i);
    if (open) {
      layer.append(el("div", "hollow still", spot));
      if (R.host) {
        layer.append(button("Computer", tx - 4, ty, "underlined", () => roomDo("room_seat", seatArgs(i, "computer"))));
        if (view.seats.length > 2) layer.append(button("Nobody", tx - 4, ty + 42, "underlined", () => roomDo("room_seat", seatArgs(i, "nobody"))));
      }
      return;
    }
    if (nobody) {
      if (R.host) layer.append(button("Open the seat", sx, one ? 150 : 100, "underlined", () => roomDo("room_seat", seatArgs(i, "open"))));
      return;
    }
    layer.append(el("div", "pile", behind));
    if (seat.who === "computer") layer.append(el("div", "unknown", { ...spot, lineHeight: spot.height, fontSize: px(Math.round(size * 0.62)) }, "?"));
    else layer.append(el("div", "pile", spot));
    if (kind === "ready") layer.append(el("div", "edge", spot));
    const status = { ready: ["ready", "status gold"], away: ["away", "status ember"], choosing: [between ? "not ready" : "choosing a deck", "status"], computer: [seat.ai === window.Lists.CLAUDE ? "Claude" : "computer", "status"] }[kind];
    if (status) {
      const said = word(status[0], tx, ty + 4, status[1]);
      layer.append(kind === "away" ? awayWord(said, seat) : said);
    }
    if (seat.who === "person") removeButton(layer, seat, i, tx - 4, ty + 42, `Remove ${seat.name} from the game`);
  }

  const seatArgs = (seat, what) => ({ seat, what, ai: null, deck: null, kind: m.setup.kind, format: m.setup.format });

  // the host's computer in a seat: its AI and its deck go to the room
  function pushComputer(i) {
    const c = m.room?.comp[i];
    if (!c) return;
    roomDo("room_seat", { seat: i, what: "computer", ai: c.ai, deck: c.deck, kind: m.setup.kind, format: m.setup.format });
  }

  // ---- the room of a draft or sealed table: up to eight seats, what is opened, the time for a pick -----------------

  const LIMITS = [0, 30, 60, 90];

  // one of the others: the name, the back of the cards to come, what they do, what the host can do with the seat
  function draftSeat(layer, seat, i, x, y) {
    const R = m.room;
    const open = seat.who === "open", nobody = seat.who === "nobody", empty = open || nobody;
    const title = open ? "Open" : nobody ? "Nobody" : seat.name;
    const size = Math.min(54, Math.max(26, Math.floor(336 / (0.48 * Math.max(1, [...title].length)))));
    layer.append(word(title, x, y + Math.round((54 - size) / 2), "engraved seat-name fr-seat" + (empty || seat.away ? " empty" : ""), { fontSize: px(size) }));
    const spot = { left: px(x + 4), top: px(y + 66), width: "88px", height: "123px", transform: `rotate(${window.Table.turned(i % 2 ? -2 : 1.5)}deg)` };
    const tx = x + 108, say = (text, cls) => layer.appendChild(word(text, tx + 4, y + 70, "status fr-status" + cls));
    const act = (text, row, what, label) => {
      const b = button(text, tx, y + 106 + row * 40, "underlined slim", () => roomDo(what[0], what[1]));
      if (label) b.setAttribute("aria-label", label);
      layer.append(b);
    };
    const seatTo = (what) => ["room_seat", { seat: i, what, kind: R.view.kind, format: R.view.format }];
    if (empty) {
      if (open) layer.append(el("div", "hollow still", spot));
      if (!R.host) return;
      if (open) { act("Computer", -1, seatTo("computer")); act("Nobody", 0, seatTo("nobody")); } else act("Open the seat", -1, seatTo("open"));
      return;
    }
    layer.append(el("div", "pile", spot));
    if (seat.who === "computer") {
      say("computer", "");
      if (R.host) act("Open the seat", 0, seatTo("open"), `Open the seat of ${seat.name}`);
      return;
    }
    if (seat.away) awayWord(say("away", " ember"), seat);
    else if (seat.ready) { layer.append(el("div", "edge", spot)); say("ready", " gold"); } else say("not ready", "");
    removeButton(layer, seat, i, tx, y + 106, `Remove ${seat.name} from the game`);
  }

  function draftRoom(layer, stage) {
    const R = m.room, view = R.view, what = view.limited, me = view.seats[view.you];
    const [c, k] = lines.crack(488, 0.028, 1440);
    const along = alongWith((x) => c - x * k);
    stage.append(window.Steel(window.Skin.slab({
      crack: along(-20, 1460), glows: [{ pts: along(-20, 330), w: 40, o: 0.6 }],
      warm: along(-20, 330), hot: along(40, 330), white: along(180, 320),
    })));
    stage.lastChild.classList.add("svg-layer");
    stage.append(layer);
    const others = view.seats.map((seat, i) => ({ seat, i })).filter((x) => x.i !== view.you);
    // four to a row, a short row in the middle
    others.forEach(({ seat, i }, n) => {
      const row = Math.floor(n / 4), inRow = Math.min(4, others.length - row * 4);
      draftSeat(layer, seat, i, 36 + (n % 4) * 356 + (4 - inRow) * 178, (others.length > 4 ? 20 : 120) + row * 220);
    });
    layer.append(el("div", "engraved you-name", { left: "22px", top: "522px" }, "You"));
    const face = window.Limited.face(host, what.pack, 344, 536, 164, -2);
    layer.append(face);
    if (me.ready && !R.host) layer.append(el("div", "edge", { left: "344px", top: "536px", width: "164px", height: "254px", transform: face.style.transform }));
    const size = Math.min(54, Math.max(28, Math.floor(390 / (0.55 * Math.max(1, [...what.name].length)))));
    layer.append(word(what.name, 548, 534 + Math.round((54 - size) / 2), "deck-name big fr-title", { maxWidth: "392px", fontSize: px(size) }));
    layer.append(word(what.kind === "draft" ? "Draft" : "Sealed", 552, 600, "engraved fr-kind"));
    layer.append(word(`${{ 3: "three", 6: "six" }[what.packs] ?? what.packs} packs`, 554, 662, "from"));
    if (what.kind === "draft") {
      layer.append(word("time for a pick", 554, 698, "from"));
      const value = what.pickSeconds ? `${what.pickSeconds} seconds` : "no limit";
      if (R.host) layer.append(button(value, 552, 722, "underlined", () => roomDo("room_pick_time", { seconds: LIMITS[(LIMITS.indexOf(what.pickSeconds) + 1) % LIMITS.length] })));
      else layer.append(word(value, 554, 726, "status"));
    }
    if (R.host) layer.append(button("Change packs", 552, 776, "underlined", () => window.Limited.open(host, true)));
    if (R.host) {
      layer.append(word(codeLabel(R), 972, 496, "from"));
      layer.append(codeWord(R, 524));
      copyButton(layer, 968, 606);
      const w = Online().waitingFor(view, true);
      if (w.start) layer.append(billet("Start", 1130, 690, 290, 66, roomEnter));
      else if (w.text) layer.append(word(w.text, 0, 742, "waiting fr-right", { left: "auto", right: "28px" }));
    } else if (!me.ready) {
      if (view.serverName) layer.append(word(view.serverName, 972, 496, "from"));
      layer.append(billet("Ready", 1130, 690, 290, 66, roomEnter));
    } else {
      if (view.serverName) layer.append(word(view.serverName, 972, 496, "from"));
      if (R.table) layer.append(word(`waiting for ${R.table}`, 0, 742, "waiting fr-right", { left: "auto", right: "28px" }));
      layer.append(button("Not ready", 0, 786, "underlined slim fr-right", () => roomDo("online_ready", { ready: false }), { left: "auto", right: "28px" }));
    }
    layer.append(button(R.closes ? "Close the table" : "Leave", 24, 838, "corner", () => leaveAsk()));
    if (m.status) layer.append(word(m.status, 560, 846, "ember small wrap"));
  }

  // the right of the table: the code and the length of the match (the host's), who is waited for, and the molten button
  function roomControls(layer, R, me, fault) {
    const view = R.view, between = view.phase === "between", ok = !!me?.deck_ok;
    if (R.host && !between) {
      layer.append(word(codeLabel(R), 972, 470, "from"));
      layer.append(codeWord(R, 500));
      copyButton(layer, 968, 584);
      if (m.claude && !view.server && window.Lists.inRoom(view.seats)) listsWord(layer, view.open_lists, () => roomDo("room_lists", { on: !view.open_lists }));
      layer.append(button(MATCH[view.games] ?? "One game", 1168, 836, "underlined match", () => roomDo("room_games", { games: view.games === 1 ? 3 : view.games === 3 ? 5 : 1 }), { width: "268px", textAlign: "center" }));
      const w = Online().waitingFor(view, ok);
      if (w.start) layer.append(billet("Start", 1130, 690, 290, 66, roomEnter));
      else if (w.text) layer.append(word(w.text, 1130, 742, "waiting"));
      return;
    }
    if (view.serverName) layer.append(word(view.serverName, 972, 450, "from"));
    if (!between) layer.append(word(MATCH[view.games] ?? "One game", 972, 476, "from match-word"));
    // what a person is to know before they say they are ready
    if (window.Lists.inRoom(view.seats)) {
      const top = between ? 476 : 510;
      layer.append(word(listsName(view.open_lists), 972, top, "from match-word"));
      layer.append(word("What Claude sees goes to Anthropic", 972, top + 34, "from match-word"));
    }
    const label = between ? "Next" : "Ready";
    if (!me?.ready) {
      if (ok && !fault) layer.append(billet(label, 1130, 690, 290, 66, roomEnter));
    } else {
      const text = between ? Online().nextWaiting(view) : R.table ? `waiting for ${R.table}` : "";
      if (text) layer.append(word(text, 1130, 742, "waiting"));
      layer.append(button("Not ready", 1126, 786, "underlined slim", () => roomDo("online_ready", { ready: false })));
    }
  }

  // Start for the host, Ready and Next for everybody else
  function roomEnter() {
    const R = m.room;
    if (!R?.view) return;
    if (R.host && R.view.phase === "lobby") roomDo("room_start", {});
    else roomDo("online_ready", { ready: true });
  }


  // a server's table is closed for everybody by its owner; the window leaves it if the server does
  function closeRoom() {
    host.invoke("room_close").then(leaveRoom).catch((e) => { m.status = String(e); host.draw(); });
  }

  // the room's own corner: leaving in the lobby is free; during a match it asks
  function leaveAsk() {
    const R = m.room;
    if (R?.view?.server && R.closes) {
      if (R.view.tour) ask("Close the tournament?", "Close it", "Stay", closeRoom);
      else closeRoom();
    } else if (R?.view?.tour?.started) leaveFirst("", leaveRoom);
    else if (R?.view?.phase === "between") leaveFirst("", leaveRoom);
    else leaveRoom();
  }

  // out of the room: told so (the app leaves it), and back to where the player was
  function quitRoom() {
    host.invoke("leave").catch(() => {});
    exitRoom();
    Object.assign(host.ui, { board: null, over: null, ask: null, match: null, stops: null, status: "", gone: null, link: null });
  }

  function exitRoom() {
    window.Limited.forget();
    window.Tour.forget();
    window.Side.close();
    m.room = null;
    if (m.keptSetup) { m.setup = m.keptSetup; m.keptSetup = null; refresh(); }
  }

  function leaveRoom() {
    quitRoom();
    host.ui.screen = "main";
    m.screen = "main";
    host.draw();
  }

  // the screen of online play: the code, the name, a table to go back to
  function openOnline() {
    m.screen = "online";
    m.online.error = "";
    m.online.busy = null;
    m.online.attempt += 1;
    window.Servers.state.more = false;
    window.Servers.load(host);
    host.invoke("online_saved").then((saved) => { m.online.saved = saved; host.draw(); }).catch(() => {});
    host.draw();
  }

  // a room that this window is going to: it is there before the app is asked, since what the room says can come before
  // the app's own answer does
  function enterRoom(isHost, code) {
    m.keptSetup = m.keptSetup ?? structuredClone(m.setup);
    m.room = { host: isHost, code: code ?? "", table: "", view: null, verdict: null, comp: {}, copied: false, closes: isHost };
    m.status = "";
  }

  // asks the app for a room, by `command`: joined, hosted or gone back to
  function goTo(command, args, isHost) {
    const o = m.online;
    const attempt = ++o.attempt;
    o.busy = isHost ? "host" : "join";
    o.error = "";
    enterRoom(isHost);
    host.draw();
    return host.invoke(command, args).then((code) => {
      if (attempt !== o.attempt) { if (!m.room) host.invoke("leave"); return; }
      if (m.room && code) m.room.code = code;
      host.draw();
    }).catch((e) => {
      if (attempt !== o.attempt) return;
      exitRoom();
      o.busy = null;
      o.error = Online().refusal(e);
      if (o.error === "That table is gone") o.saved = null;
      host.draw();
    });
  }

  // a table for a draft or sealed: `what` is what the start screen chose
  const hostDraft = async (what) => {
    // other packs are another table: a server's is closed first, else it would stay there
    if (m.room?.view?.server && m.room.closes) {
      await host.invoke("room_close").catch(() => {});
      quitRoom();
    }
    m.screen = "online";
    return goTo("online_host_limited", { ...what, server: window.Servers.state.chosen }, true);
  };
  const join = () => goTo("online_join", { code: m.online.address || m.online.code }, false);
  const hostIt = () => goTo("online_host", { kind: m.setup.kind, format: m.setup.format, games: m.setup.games, planechase: !!m.setup.planechase, communal: !!m.setup.communal, server: window.Servers.state.chosen, openLists: !!m.setup.open_lists }, true);
  const openTournament = () => { m.screen = "online"; return goTo("online_host", window.Servers.asked(), true); };
  // whether what was typed or pasted is enough to join with
  const canJoin = () => (m.online.address ? Online().wholeAddress(Online().address(m.online.address)) : Online().whole(m.online.code));
  // what was pasted: an address of a server's table, or a code
  function takePasted(text) {
    const address = Online().address(text);
    Object.assign(m.online, { address: address ?? "", code: address ? "" : Online().pasted(text), error: "" });
  }
  const goBack = () => goTo("online_rejoin", {}, false);

  const [LEVEL_ON, SLOPE_ON] = lines.crack(520, 0.05, 1440);
  const crackOn = (x) => LEVEL_ON - x * SLOPE_ON;
  const alongOn = alongWith(crackOn);
  let focusCode = true;

  function onlineScreen(layer, stage) {
    const o = m.online, code = o.code, n = code.length, address = o.address, whole = canJoin();
    const end = address ? (whole ? 1170 : 420) : n ? 60 + n * 108 : 0;
    const warm = end ? alongOn(-20, end) : [];
    stage.append(window.Steel(window.Skin.slab({
      crack: alongOn(-20, 1460), glows: end ? [{ pts: warm, w: 40, o: 0.6 }] : [],
      warm, hot: end ? alongOn(Math.max(-20, end - 260), end) : [], white: end ? alongOn(Math.max(-20, end - 150), end - 6) : [],
    })));
    stage.lastChild.classList.add("svg-layer");
    stage.append(layer);
    layer.append(el("h2", "engraved screen-title online-title", { left: "50px", top: "34px" }, "Online with friends"));
    const typed = (value) => {
      const found = Online().address(value);
      Object.assign(o, { address: found ? value : "", code: found ? "" : Online().normalize(value), error: "" });
      focusCode = true;
      host.draw();
    };
    let input;
    if (address) {
      // a server's table: its long address, shown short, and whose server it is
      layer.append(word(window.Servers.nameOf(address) ?? "New server", 62, 130, "engraved srv-server"));
      input = window.Servers.addressBox(layer, address, 60, 196, 1070, 116, 66, typed);
    } else {
      for (let i = 0; i < 10; i++) {
        layer.append(el("div", "code-slot" + (i === n ? " next" : "") + (o.error && Online().whole(code) ? " wrong" : ""), { left: px(60 + i * 100 + (i > 4 ? 44 : 0)) }, code[i] ?? ""));
      }
      layer.append(el("div", "engraved dash", { left: "562px", top: "206px" }, "–"));
      input = el("input", "code-input", { left: "60px", top: "190px", width: "1070px", height: "130px" });
      input.setAttribute("aria-label", "Code");
      input.setAttribute("autocomplete", "off");
      input.setAttribute("spellcheck", "false");
      input.value = code;
      input.oninput = () => typed(input.value);
      layer.append(input);
    }
    input.disabled = !!o.busy;
    input.onpaste = (e) => { e.preventDefault(); takePasted(e.clipboardData?.getData("text")); focusCode = true; host.draw(); };
    if (focusCode && !o.busy) { focusCode = false; setTimeout(() => { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }, 0); }
    if (o.error) layer.append(word(o.error, 64, 344, "ember wrong-line"));
    else if (!o.busy) {
      layer.append(button("Paste", 60, 342, "underlined", () => {
        const take = (t) => { takePasted(t); host.draw(); };
        host.invoke("paste_code").then((t) => { if (t) take(t); else { focusCode = true; host.draw(); } }).catch(() => {});
      }));
    }
    layer.append(word("your name", 62, 576, "from"));
    const name = el("input", "online-name", { left: "56px", top: "606px", width: "420px", height: "84px" });
    name.setAttribute("aria-label", "Your name");
    name.maxLength = 24;
    name.value = m.settings?.name ?? "";
    name.onchange = () => {
      if (!m.settings) return;
      m.settings.name = name.value.trim();
      host.invoke("save_settings", { settings: m.settings }).catch(() => {});
    };
    layer.append(name);
    layer.append(el("div", "name-line", { left: "60px", top: "694px", width: "330px", height: "3px" }));
    // a table that was left in the middle of a game, and can be gone back to
    const back = Online().goBack(o.saved, m.catalog?.kinds);
    if (back) {
      for (const [i, turn] of [-6, 4].entries()) layer.append(el("div", "pile", { left: px(600 + i * 50), top: px(612 - i * 4), width: "96px", height: "134px", transform: `rotate(${window.Table.turned(turn)}deg)` }));
      layer.append(word(back.title, 784, 626, "engraved goback-title"));
      if (back.line) layer.append(word(back.line, 786, 668, "from"));
      layer.append(button("Go back", 782, 696, "underlined", goBack));
    }
    const server = window.Servers.chosen();
    if (!whole && !address) window.Servers.where(layer, serverParts(), Math.round(crackOn(520)) + 20);
    if (o.busy) layer.append(word(o.busy === "join" ? "Joining" : "Opening", whole ? 1180 : 1090, whole ? 212 : 724, "engraved busy"));
    else if (whole) {
      layer.append(billet("Join", 1168, 186, 250, 72, join));
      layer.append(button("Host", 1226, 742, "item-link", hostIt));
    } else layer.append(billet("Open table", 1090, 700, 328, 66, hostIt));
    // a tournament needs a server to run it
    if (!o.busy && server && !whole && !address) layer.append(button("Tournament", 990, 832, "underlined", () => window.Servers.openTour(serverParts()), { width: "200px", textAlign: "right" }));
    // draft and sealed with friends, once the app can do it: what is opened is chosen on its own screen first
    if (!o.busy && m.catalog?.draftOnline) layer.append(button("Draft or sealed", 1166, 832, "underlined", () => window.Limited.open(host, true), { width: "252px", textAlign: "right" }));
    layer.append(button("Back", 24, 838, "corner", () => { o.attempt += 1; if (o.busy) { host.invoke("leave").catch(() => {}); exitRoom(); } o.busy = null; m.screen = "main"; host.draw(); }));
  }

  // what the screens of servers use of the menus
  function serverParts() {
    return {
      word, button, billet, ask, state: m, get host() { return host; }, open: openTournament,
      // the steel with a crack across it; how high the crack is at a place
      slab: (stage, y0, rise, hot) => {
        const [c, k] = lines.crack(y0, rise / 1440, 1440);
        const at = (x) => c - x * k, to = alongWith(at), warm = to(-20, hot);
        stage.append(window.Steel(window.Skin.slab({ crack: to(-20, 1460), glows: [{ pts: warm, w: 40, o: 0.55 }], warm, hot: to(-20, Math.max(0, hot - 90)), white: to(-20, Math.max(0, hot - 180)) })));
        stage.lastChild.classList.add("svg-layer");
        return at;
      },
    };
  }

  // ---- what the app tells of the room ---------------------------------------------------------------------------

  function sendDeck() {
    if (!m.room) return;
    m.room.verdict = null;
    host.invoke("online_deck", { kind: m.setup.kind, format: m.setup.format, deck: m.setup.you.deck, planes: m.setup.you.planes ?? null }).catch((e) => { m.status = String(e); host.draw(); });
  }

  // the host's computers: each has its AI and a deck that fits the game
  function syncComputers() {
    const R = m.room;
    if (!R.host) return;
    R.view.seats.forEach((seat, i) => {
      // the computers of a draft bring no deck and have no settings
      if (R.view.limited) return;
      if (seat.who !== "computer") { delete R.comp[i]; return; }
      const c = (R.comp[i] ??= { ai: seat.ai ?? "Default", deck: kindOf().commander ? "random:commander" : "random:colors", bracket: 5, seated: true });
      c.name = seat.name;
      c.ai = seat.ai ?? c.ai;
      fitSeat(c);
    });
  }

  function gotRoom(view) {
    const R = m.room;
    if (!R) return;
    const first = !R.view;
    // at a server's table the room says whose it is, and its address is the code
    if (view.server) {
      R.host = !!view.yours;
      R.code = view.code;
      R.closes = R.host && (view.tour ? view.phase === "lobby" || view.you == null : view.phase === "lobby" && !view.limited?.started);
    } else R.closes = R.host;
    if (view.tour) { gotTour(view, first); return; }
    // the next game of a match begins: the one that was over is done with, wherever the player is. (In a draft or sealed
    // event it may be the match of others.)
    if (!view.limited && R.view?.phase === "between" && view.phase === "playing") host.nextBegins();
    R.view = view;
    window.Avatar.names(Object.fromEntries(view.seats.filter((x) => x.name).map((x) => [x.name, x.avatar ?? ""])));
    if (first) Object.assign(m.online, { busy: null, saved: null, code: "", address: "" });
    // an event that has begun moves between its screens by what the app says of it (limited.js)
    if (view.limited?.started) {
      if (host.ui.screen === "main" && (m.screen === "setup" || m.screen === "online")) window.Limited.follow(host);
      host.draw();
      return;
    }
    m.setup.kind = view.kind;
    m.setup.format = view.format;
    m.setup.games = view.games;
    m.setup.planechase = !!view.planechase;
    m.setup.communal = !!view.communal;
    syncComputers();
    const before = m.setup.you.deck;
    fitDecks();
    refresh();
    // the sideboard screen stays while there is a next game to do it for, and what is being swapped with it
    if (m.screen === "side") {
      if (view.phase === "between" && view.sideboard) { host.draw(); return; }
      window.Side.close();
      m.screen = "setup";
      host.ui.screen = view.phase === "playing" ? null : "main";
    }
    // a draft has no deck to bring
    if (!view.limited && (first || m.setup.you.deck !== before)) sendDeck();
    // a game that has just ended stays on the table until the player goes on
    const ended = host.ui.over && !host.ui.screen;
    if (view.phase === "lobby" || view.phase === "between") { if (!ended) { host.ui.screen = "main"; m.screen = "setup"; } }
    else if (view.phase === "playing" && (first || m.screen === "setup")) host.ui.screen = null;
    host.draw();
  }

  // the room of a tournament: its lobby, then its rounds. The matches are on the table only when the player goes there
  function gotTour(view, first) {
    const R = m.room;
    R.view = view;
    window.Avatar.names(Object.fromEntries(view.seats.filter((x) => x.name).map((x) => [x.name, x.avatar ?? ""])));
    if (first) {
      Object.assign(m.online, { busy: null, saved: null, code: "", address: "" });
      m.screen = "setup";
      if (!view.tour.started) host.ui.screen = "main";
    }
    if (!view.tour.started) {
      m.setup.kind = view.kind;
      m.setup.format = view.format;
      m.setup.games = view.games;
      const before = m.setup.you.deck;
      fitDecks();
      refresh();
      if (view.you != null && (first || m.setup.you.deck !== before)) sendDeck();
    }
    host.draw();
  }

  // what the screens of a tournament use of the menus
  function tourParts() {
    const R = m.room, mine = () => deckById(m.setup.you.deck);
    const fault = () => problemOf(m.setup.you.deck) ?? (R.verdict && !R.verdict.ok ? [R.verdict.short ?? "Not fit", R.verdict.long ?? ""] : null);
    return {
      room: R, run: roomDo, copy: copyCode, leave: leaveAsk, done: leaveRoom, close: leaveAsk, status: m.status, fault,
      top: () => mine()?.top,
      // the deck that is brought, in the lobby of who plays
      deck: (layer, at) => {
        const me = R.view.seats[R.view.you], d = mine();
        deckPile(layer, d, at.x, at.y, at.size, -2, { label: "Your deck", onclick: () => openPicker(-1) });
        if (me.ready) layer.append(el("div", "edge", { left: px(at.x), top: px(at.y), width: px(at.size), height: px(Math.round(at.size * 1.4)), transform: `rotate(${window.Table.turned(-2)}deg)` }));
        const name = d ? d.name : randomName(m.setup.you.deck);
        const size = Math.min(48, Math.max(26, Math.floor(380 / (name.length * 0.47))));
        layer.append(fitted(word(name, at.name.x, at.name.y, "deck-name big", { maxWidth: "390px", fontSize: px(size) })));
        if (d?.colors) pips(layer, d.colors, at.name.x + 4, at.name.y + 66, 30);
        if (!me.ready || R.host) layer.append(button("Change deck", at.name.x - 2, at.name.y + 110, "underlined", () => openPicker(-1)));
        const bad = fault();
        if (bad) layer.append(word(bad[0], at.name.x + 2, at.name.y + 160, "ember", { title: bad[1] }));
      },
      // to this person's table: at once, or as soon as it is there
      play: () => {
        if (host.ui.board) host.ui.screen = null;
        else window.Tour.wantTable = true;
        host.draw();
      },
    };
  }

  const roomApi = {
    open: openOnline,
    welcome: (w) => { if (m.room) { m.room.table = w.table || w.name; host.draw(); } },
    verdict: (v) => { if (m.room) { m.room.verdict = v; host.draw(); } },
    room: gotRoom,
    hostDraft,
    // turned away before the room said how it is: the screen of the code says why
    refused: (words) => {
      if (!m.room || m.room.view) return false;
      exitRoom();
      m.online.attempt += 1;
      Object.assign(m.online, { busy: null, error: words });
      host.draw();
      return true;
    },
    // out of the room for good: the table that is drawn says so, and `leave` goes back to the menu
    over: () => { exitRoom(); },
    leave: leaveRoom,
    // from the table after a game to the room: for the next game, if `ready` at once
    show: (ready) => {
      host.ui.screen = "main";
      m.screen = "setup";
      if (ready) roomDo("online_ready", { ready: true });
      host.draw();
    },
    // the host of a table of friends, who may take anybody out; at a server's table nobody can
    host: () => !!m.room?.host && !m.room.view?.server,
    tour: () => !!m.room?.view?.tour,
    server: () => !!m.room?.view?.server,
    // somebody at a server's table who is away, by name: for how long as the server said it, and whether they may be
    // taken out now
    away: (name, now) => {
      const view = m.room?.view;
      if (!view?.server) return null;
      const seat = view.seats.findIndex((x) => x.name === name && x.away);
      if (seat < 0) return null;
      const who = view.seats[seat];
      return { text: who.away_for == null ? null : window.Tour.awayWords(who, view.sentAt, now), removable: !!who.removable, seat };
    },
    removeAway: (seat, name) => {
      host.ui.question = { text: `Remove ${name} from the game?`, yes: "Remove", no: "Keep", go: () => roomDo("room_remove_away", { seat }) };
      host.draw();
    },
    in: () => !!m.room,
    event: inEvent,
    playing: () => !m.room?.view?.tour && m.room?.view?.phase === "playing",
    // a window that is reloaded: where the room was
    resume: (view, o = {}) => {
      if (!view) return;
      if (!m.room) { enterRoom(!!o.host, o.code); m.room.table = o.table ?? ""; m.screen = "setup"; }
      gotRoom(view);
    },
    // the player's own seat in the room, and whether it is the host who sees the buttons at the table
    removeAsk: (pid, name) => {
      if (!m.room?.host) return;
      host.ui.question = { text: `Remove ${name} from the game?`, yes: "Remove", no: "Keep", go: () => roomDo("room_remove_player", { player: pid }) };
      host.draw();
    },
  };

  function start() {
    const s = m.setup;
    const faults = [s.you, ...s.seats.slice(0, many() ? 3 : 1).filter((x) => x.seated)].map((x) => problemOf(x.deck)).filter(Boolean);
    if (faults.length) {
      m.status = "Choose decks that can be played here.";
      host.draw();
      return;
    }
    const planes = planesFault();
    if (planes) {
      m.status = planes;
      host.draw();
      return;
    }
    leaveFirst("Leave the game in progress?", () => {
      // who has which picture at this table
      const faces = { [m.settings?.name?.trim() || "You"]: m.settings?.avatar ?? "" };
      for (const x of s.seats.slice(0, many() ? 3 : 1)) if (x.seated) faces[x.name] = x.avatar ?? "";
      window.Avatar.names(faces);
      m.status = "Shuffling…";
      host.draw();
      host.start(s).then(() => { m.status = ""; }).catch((e) => { m.status = String(e); host.draw(); });
    });
  }

  // what is wrong with the planar decks that were picked for this game, if anything: the same words the app has
  function planesFault() {
    const s = m.setup;
    if (!s.planechase) return null;
    const kinds = new Map((m.catalog.planes ?? []).map((x) => [x.name, x.kind]));
    const players = playersAtTable();
    const seats = [["You", s.you], ...s.seats.slice(0, many() ? 3 : 1).filter((x) => x.seated).map((x) => [x.name, x])];
    const picks = (x, d) => (x.planes?.from === "picked" ? x.planes.picked : x.planes?.from === "deck" ? d?.plane_names ?? [] : []);
    if (s.communal) {
      const all = [...new Set(seats.flatMap(([, x]) => picks(x, deckById(x.deck))))];
      return all.length ? window.Planes.fault(all, kinds, players, true) : null;
    }
    for (const [name, x] of seats) {
      const names = picks(x, deckById(x.deck));
      const bad = names.length ? window.Planes.fault(names, kinds, players, false) : null;
      if (bad) return `${name}: ${bad}`;
    }
    return null;
  }

  // ---- the deck picker ----------------------------------------------------------------------------------------

  // the decks to build: every deck of yours and Forge's, and new ones
  function openDecks() {
    m.pick = { who: -1, edit: true, tab: "yours", q: "", picked: null, scroll: 0 };
    m.screen = "picker";
    host.draw();
  }

  // back from the builder: the decks as they were left, with the deck that was open picked
  function toDecks(id) {
    const was = m.picked, d = deckById(id);
    m.picked = null;
    m.screen = "picker";
    m.pick = { who: -1, edit: true, tab: "yours", q: "", scroll: 0, ...was, picked: d ? id : null };
    // a new deck, or a copy of one of Forge's, is among yours, and may be of another format than the one chosen
    if (d && m.pick.tab !== (d.yours ? "yours" : "forge")) Object.assign(m.pick, { tab: d.yours ? "yours" : "forge", q: "", scroll: 0 });
    if (d && m.pick.fmt && m.pick.fmt !== "All" && m.pick.fmt !== d.format) m.pick.fmt = "All";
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

  // the seat a deck is picked for: yours (-1), one of the setup's, or a computer of the room's host ("r" and its seat)
  const seatOf = (who) => (typeof who === "string" ? m.room.comp[Number(who.slice(1))] : who < 0 ? m.setup.you : m.setup.seats[who]);

  function openPicker(who) {
    const seat = seatOf(who);
    const d = deckById(seat.deck);
    m.pick = { who, tab: seat.deck.startsWith("random:") ? "random" : d?.yours ? "yours" : "forge", q: "", picked: seat.deck, bracket: seat.bracket ?? 5, scroll: 0 };
    m.screen = "picker";
    host.draw();
  }

  function pickerSeat() {
    return seatOf(m.pick.who);
  }

  function choose() {
    if (m.pick.edit) {
      const id = m.pick.picked;
      if (!id) return;
      m.picked = m.pick;
      m.pick = null;
      window.Decks.open(host, id);
      return;
    }
    const seat = pickerSeat();
    seat.deck = m.pick.picked;
    seat.bracket = m.pick.bracket;
    const who = m.pick.who;
    m.pick = null;
    m.screen = "setup";
    m.status = "";
    save();
    // in a room the deck goes to the room: yours to be judged, a computer's to be kept for the game
    if (m.room && who === -1) sendDeck();
    else if (m.room && typeof who === "string") pushComputer(Number(who.slice(1)));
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
    head.append(el("h2", null, null, m.pick.edit ? "Decks" : m.pick.who === -1 ? "Your deck" : `${seat.name}'s deck`), el("span", "pick-kind", null, kindWord));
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
      const row = el("div", "pick-formats", { left: "40px", top: "148px" });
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
      find.insertAdjacentHTML("beforeend", window.Skin.glass(34));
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
    const box = el("div", "pick-box", { left: "0px", top: "192px", width: px(W), height: "698px" });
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
            const hollow = el("button", "hollow", { left: px(x), top: px(y), width: "130px", height: "182px", transform: `rotate(${window.Table.turned(t)}deg)` }, "+");
            hollow.setAttribute("aria-label", d.name);
            // there is nothing to look at first: a new deck opens at once
            hollow.onclick = () => { m.pick.picked = d.id; choose(); };
            inner.append(hollow);
            inner.append(el("div", "pick-label", { left: px(x - 45), top: px(y + 204) }, d.name));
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
    box.onscroll = () => { if (m.pick) { m.pick.scroll = box.scrollTop; lay(); } };
    layer.append(box);
    box.scrollTop = m.pick.scroll;
    lay();
    setTimeout(() => { if (m.pick) { box.scrollTop = m.pick.scroll; lay(); } }, 0);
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
    if (m.screen === "side") { window.Side.draw(stage, host); if (m.ask) { const over = el("div", "layer menus"); stage.append(over); askPanel(over); } return; }
    if (m.screen === "puzzles") { window.Puzzles.draw(stage, host); if (m.ask) { const over = el("div", "layer menus"); stage.append(over); askPanel(over); } return; }
    if (m.screen === "online") onlineScreen(layer, stage);
    else if (m.screen === "server" && window.Servers.state.form) window.Servers.form(layer, stage, serverParts());
    else if (m.screen === "toursetup") window.Servers.tourSetup(layer, stage, serverParts(), m.catalog?.formats.more ?? []);
    else if (m.screen === "setup" && m.setup) { askClaude(); setupTable(layer, stage); }
    else if (m.screen === "picker" && m.pick) picker(layer, stage);
    else if (m.screen === "planes" && m.planes) planesScreen(layer, stage);
    else if (m.screen.startsWith("settings") && m.settings) window.Settings.draw(layer, stage, api);
    else if (m.screen === "credits") credits(layer, stage);
    else { m.screen = "main"; mainMenu(layer, stage); }
    if (stage.querySelector("[data-fit]")) window.Tour.fit(stage);
    if (m.ask) {
      // the tournament screens draw layers of their own: the question goes over those
      if (layer.parentNode === stage) askPanel(layer);
      else { const over = el("div", "layer menus"); stage.append(over); askPanel(over); }
    }
  }

  // Enter starts (or chooses), Escape goes back
  function key(e) {
    // letters and paste go to the code, wherever the focus was
    if (m.screen === "online" && !m.online.busy && e.target?.tagName !== "INPUT" && (e.key.length === 1 || /^[vV]$/.test(e.key))) {
      const input = document.querySelector(".code-input");
      if (input && !m.ask) { input.focus(); return false; }
    }
    if (m.ask) {
      if (e.key === "Escape") { m.ask = null; host.draw(); }
      else if (e.key === "Enter") { const a = m.ask; m.ask = null; a.go(); }
      return true;
    }
    if (m.screen === "decks") return window.Decks.key(e);
    if (m.screen === "side") return window.Side.key(e);
    if (m.screen === "limited") return window.Limited.key(e);
    if (window.Settings.rebinding?.() && m.screen.startsWith("settings")) return window.Settings.key(e);
    if (e.key === "Escape" && m.room) return true;
    // the screens of a server: back to online play
    if (m.screen === "server" || m.screen === "toursetup") {
      if (e.key === "Escape") { window.Servers.done(serverParts()); return true; }
      if (e.key === "Enter" && e.target?.tagName !== "BUTTON") {
        if (m.screen === "server") window.Servers.save(serverParts());
        else openTournament();
        return true;
      }
      return false;
    }
    if (e.key === "Escape") {
      if (m.more) m.more = false;
      else if (m.screen === "settings-playing" || m.screen === "settings-table") m.screen = "settings";
      else if (m.screen === "picker") { closePicker(); return true; }
      else if (m.screen === "planes") { closePlanes(); return true; }
      else if (m.screen === "main") { if (inGame()) { host.back(); return true; } }
      else m.screen = "main";
      host.draw();
      return true;
    }
    if (e.key === "Enter") {
      // a button that has the focus is pressed by Enter itself; the rounds of a tournament have nothing else for it
      if (e.target?.tagName === "BUTTON" && (m.screen === "online" || m.room?.view?.tour)) return false;
      if (m.screen === "setup" && m.room?.view?.tour?.started) return false;
      if (m.screen === "puzzles") return window.Puzzles.key(e);
      if (e.target?.tagName === "INPUT" && m.screen.startsWith("settings")) return false;
      if (m.screen === "online") {
        const o = m.online;
        if (!o.busy) { if (canJoin()) join(); else if (!o.code && !o.address) hostIt(); }
      } else if (m.screen === "setup" && m.room) roomEnter();
      else if (m.screen === "setup") start();
      else if (m.screen === "picker") choose();
      else if (m.screen === "planes") choosePlanes();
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
  // where the look for a newer version is (`update_state`)
  const updating = (s) => { m.updating = s; host?.draw(); };

  return { draw, key, load, askClaude, button, billet, updated, updating, ask, leaveFirst, openPuzzles, questionLayer, room: roomApi, state: m, openSetup, tryDeck, toDecks, build, host: () => host, limited: () => window.Limited.open(host) };
})();
