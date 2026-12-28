// A tournament on a server: its lobby, the rounds, the end. Everything is counted by the server; this window only shows
// it. The functions at the top decide what is said and where it stands (`ui/tour.test.js` tests them); below them the
// screens are drawn with the parts of the menus. Names are what others chose: they are set as text, never as HTML.
"use strict";

(() => {
  const Online = typeof require === "function" && typeof module !== "undefined" ? require("./online.js") : window.Online;

  // ---- what is said ------------------------------------------------------------------------------------------------

  const MATCH = { 1: "one game", 3: "best of three", 5: "best of five" };

  function title(kind, format) {
    if (kind === "commander") return "Commander tournament";
    return format && format !== "Any" ? `${format} tournament` : "Tournament";
  }

  // "13 players · best of three · 4 rounds · 50 minutes"
  function subtitle(view, players) {
    const t = view.tour;
    return [
      `${players} ${players === 1 ? "player" : "players"}`,
      view.kind === "commander" ? "" : MATCH[view.games] ?? "",
      t.rounds_now ? `${t.rounds_now} ${t.rounds_now === 1 ? "round" : "rounds"}` : "",
      t.minutes ? `${t.minutes} minutes` : "no time limit",
    ].filter(Boolean).join(" \u00b7 ");
  }

  // the word under a name in the lobby
  function seatWord(seat, kind, format) {
    if (seat.away) return { text: "away", cls: " ember" };
    if (seat.deck_bad) return { text: kind !== "commander" && format && format !== "Any" ? `not ${format} legal` : "not legal", cls: " ember" };
    return seat.ready ? { text: "ready", cls: " gold" } : { text: "choosing a deck", cls: "" };
  }

  // whether the organiser can start, and what is waited for; `view.you` is their seat if they play
  function startState(view) {
    const people = view.seats.map((s, i) => ({ s, i })).filter((x) => x.s.who === "person");
    const late = people.filter((x) => x.i !== view.you && !x.s.ready).length;
    const mine = view.you == null || view.seats[view.you]?.deck_ok;
    const text = late ? `waiting for ${late} ${late === 1 ? "player" : "players"}` : people.length < 2 ? "waiting for players" : "";
    return { start: !text && !!mine, text };
  }

  // ---- the time -----------------------------------------------------------------------------------------------------

  const elapsed = (sentAt, now) => Math.max(0, Math.floor((now - (sentAt ?? now)) / 1000));

  // at the top of the rounds: what is left of the round, or that it is over; null without a limit
  function timeWords(t, now) {
    if (t.stage === "over") return null;
    if (t.time_over) return "time over";
    if (t.time_left == null) return null;
    const left = t.time_left - elapsed(t.sentAt, now);
    return left > 0 ? `${Online.clock(left * 1000)} left` : "time over";
  }

  // for how long somebody has been away
  function awayWords(player, sentAt, now) {
    if (player.away_for == null) return "away";
    return `away ${Online.clock((player.away_for + elapsed(sentAt, now)) * 1000)}`;
  }

  // on the table, once the round's time is over
  function turnsWords(n) {
    if (n == null) return null;
    return n > 1 ? `${n} more turns` : n === 1 ? "1 more turn" : "last turn";
  }

  // ---- where this person is -----------------------------------------------------------------------------------------

  const current = (t) => t.rounds[t.rounds.length - 1] ?? [];

  // the number of this person's table in the round that is played, or -1
  const myTable = (t) => (t.you == null ? -1 : current(t).findIndex((x) => x.seats.includes(t.you)));

  // `over`; `organise` (no seat); `out`; `bye`; `play` (their match is on); `done`; `none`
  function myState(t) {
    if (t.stage === "over") return "over";
    if (t.you == null) return "organise";
    if (t.people[t.you]?.left) return "out";
    const table = current(t)[myTable(t)];
    if (!table) return "none";
    if (table.seats.length === 1) return "bye";
    return table.done ? "done" : "play";
  }

  const unfinished = (t) => current(t).filter((x) => !x.done && x.seats.length > 1).length;

  // under the tables once a person's own match is done
  function doneWords(t) {
    if (t.can_go_on) return t.host ? "every match is done" : "waiting for the next round";
    const n = unfinished(t);
    const one = t.kind === "commander" ? "table" : "match", many = t.kind === "commander" ? "tables" : "matches";
    return n ? `waiting for ${n} ${n === 1 ? one : many}` : "";
  }

  // whether a running table may be watched: whoever has no match of their own to play
  const mayWatch = (t) => ["organise", "bye", "done", "out", "none"].includes(myState(t));

  function result(table, you) {
    const k = table.seats.indexOf(you);
    const mine = table.wins[k] ?? 0, theirs = Math.max(0, ...table.wins.filter((_, i) => i !== k));
    return `${mine > theirs ? "won" : mine < theirs ? "lost" : "drawn"} ${mine}\u2013${theirs}`;
  }

  const record = (p) => `${p.won}\u2013${p.lost}${p.drawn ? `\u2013${p.drawn}` : ""}`;

  function ordinal(n) {
    const tail = n % 100 > 10 && n % 100 < 14 ? "th" : ["th", "st", "nd", "rd"][n % 10] ?? "th";
    return `${n}${tail}`;
  }

  // the word after a name in the standings
  const stateWord = (player) => (player.left ? "left" : player.away ? "away" : "");

  // the points table: two columns up to 22, three above
  function standingsLayout(n, over = false) {
    if (n <= 14) return over ? { cols: 2, rows: 7, x: 530, wide: 448, y: 604, step: 31, points: 324, name: 250 } : { cols: 2, rows: 7, x: 640, wide: 400, y: 604, step: 31, points: 316, name: 240 };
    if (n <= 22) return over ? { cols: 2, rows: 11, x: 530, wide: 448, y: 584, step: 26.5, points: 324, name: 250 } : { cols: 2, rows: 11, x: 640, wide: 400, y: 584, step: 26.5, points: 316, name: 240 };
    const rows = Math.ceil(n / 3);
    return over ? { cols: 3, rows, x: 316, wide: 376, y: 584, step: 26.5, points: 258, name: 186 } : { cols: 3, rows, x: 462, wide: 326, y: 584, step: 26.5, points: 252, name: 180 };
  }

  // where the tables of a round stand over the crack: `n` of them (a bye counts); `gone`: somebody at one is away
  function tablesLayout(n, commander, gone = false) {
    if (commander) {
      const few = n <= 4;
      return { dense: true, at: (i) => ({ x: 60 + (i % 4) * 340, y: (few ? 120 : 96) + Math.floor(i / 4) * 160 }), head: few ? 30 : 28, row: few ? 34 : 30 };
    }
    if (n <= 8) return { dense: false, at: (i) => ({ x: 60 + (i % 4) * 340, y: 120 + Math.floor(i / 4) * (gone ? 130 : 120) }) };
    const rows = Math.ceil(n / 4);
    return { dense: true, at: (i) => ({ x: 60 + Math.floor(i / rows) * 340, y: 94 + (i % rows) * 84 }) };
  }

  // the rounds along the crack: where each word begins (the one that is played is bigger and takes more room)
  function stepsAt(total, now) {
    if (total <= 4) return Array.from({ length: total }, (_, i) => 60 + i * 340);
    if (total === 5) return Array.from({ length: total }, (_, i) => 60 + i * 270);
    const extra = 90, step = (1190 - extra) / (total - 1);
    return Array.from({ length: total }, (_, i) => Math.round(60 + i * step + (now >= 0 && i > now ? extra : 0)));
  }

  const api = { title, subtitle, seatWord, startState, timeWords, awayWords, turnsWords, current, myTable, myState, unfinished, doneWords, mayWatch, result, record, ordinal, stateWord, standingsLayout, tablesLayout, stepsAt };
  if (typeof module !== "undefined" && module.exports) { module.exports = api; return; }

  // ---- the screens ---------------------------------------------------------------------------------------------------

  const { el, px } = window.Table;
  const M = () => window.Menus;
  // the tournament as the app last said it, and the round that is looked at (null: the one that is played)
  const own = { state: null, shown: null, status: "", wantTable: false };

  const word = (text, x, y, cls, style = {}) => el("div", "mword " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);
  const right = (text, from, y, cls) => word(text, 0, y, cls, { left: "auto", right: px(from) });
  const button = (text, x, y, cls, onclick, style) => M().button(text, x, y, cls, onclick, style);
  const corner = (text, onclick) => button(text, 24, 838, "corner", onclick);
  // the molten billet; at its left in the place with `left`
  function billet(text, x, y, w, size, onclick, left) {
    const b = M().billet(text, x, y, w, size, onclick);
    b.style.whiteSpace = "nowrap";
    if (left) b.style.left = px(x);
    return b;
  }
  const notYet = (b) => { b.disabled = true; b.classList.add("not-yet"); return b; };
  const stud = (x, y, d, on, cls, label, text) => {
    const e = el("div", `${cls}${on ? (cls.startsWith("stud") ? " on" : " hot") : ""}`, { left: px(x), top: px(y), width: px(d), height: px(d), ...(text != null && { lineHeight: px(d) }) }, text ?? "");
    e.setAttribute("role", "img");
    e.setAttribute("aria-label", label);
    return e;
  };

  // words whose time runs on without the screen being drawn again (`tick`)
  const clocks = new Map();
  function running(e, text) {
    e.dataset.clock = "";
    clocks.set(e, text);
    e.textContent = text(Date.now()) ?? "";
    return e;
  }
  function tick() {
    for (const [e, text] of clocks) {
      if (!e.isConnected) { clocks.delete(e); continue; }
      const t = text(Date.now()) ?? "";
      if (e.textContent !== t) e.textContent = t;
    }
  }

  const level = (y0, rise) => {
    const [c, k] = window.Skin.lines.crack(y0, rise / 1440, 1440);
    return (x) => c - x * k;
  };
  // the steel with its crack, molten as far as `hot`
  function slab(stage, y0, rise, hot) {
    const at = level(y0, rise), jag = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5, -6, 7, -9, 4, 8, -5, 6].map(window.Skin.lines.jag);
    const pts = [];
    for (let x = -20, i = 0; x <= 1470; x += 90, i += 1) pts.push([x, at(x) + (i ? jag[i % jag.length] : 0)]);
    const molten = pts.filter((p) => p[0] <= hot);
    stage.append(window.Steel(window.Skin.slab({
      crack: pts, glows: molten.length > 1 ? [{ pts: molten, w: 40, o: 0.55 }] : [], warm: molten.length > 1 ? molten : undefined,
      hot: molten.length > 2 ? molten.slice(0, -1) : undefined, white: molten.length > 3 ? molten.slice(0, -2) : undefined,
    })));
    stage.lastChild.classList.add("svg-layer");
    const layer = el("div", "layer menus lm srv");
    stage.append(layer);
    return { layer, at };
  }

  const heading = (layer, text, server) => {
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, text));
    if (server) layer.append(right(server, 32, 44, "from srv-at"));
  };

  // (the whole numbers of scrollWidth miss a part of a pixel, which already draws the ellipsis)
  function tooWide(e) {
    const words = document.createRange();
    words.selectNodeContents(e);
    return e.scrollWidth > e.clientWidth || words.getBoundingClientRect().width > e.getBoundingClientRect().width + 0.2;
  }
  // a skin's letters are as wide as they are: what does not fit its place is set smaller until it does
  function shrink(stage) {
    for (const e of stage.querySelectorAll("[data-fit]")) {
      // from the size it was given, not from what it was made before
      e.dataset.fit ||= e.style.fontSize || " ";
      e.style.fontSize = e.dataset.fit.trim();
      let size = parseFloat(getComputedStyle(e).fontSize);
      // (never too small to read: the rest is cut with an ellipsis)
      while (tooWide(e) && size > Number(e.dataset.min ?? 14)) e.style.setProperty("font-size", px((size -= 1)), "important");
    }
    // a button is as wide as its word: it is kept to the distance to what stands beside it
    for (const e of stage.querySelectorAll("[data-max]")) {
      e.dataset.was ??= e.style.fontSize || " ";
      e.style.fontSize = e.dataset.was.trim();
      let size = parseFloat(getComputedStyle(e).fontSize);
      while (e.offsetWidth > Number(e.dataset.max) && size > 14) e.style.setProperty("font-size", px((size -= 1)), "important");
    }
    // and what stands behind such a word makes way for it
    for (const e of stage.querySelectorAll("[data-gap]")) {
      const before = e.before_, gap = Number(e.dataset.gap);
      e.style.left = px(Math.max(Number(e.dataset.at), before.offsetLeft + before.offsetWidth + gap));
    }
  }
  // `e` stands at `at`, or `gap` behind the end of `before` if that is further
  const behind = (e, before, at, gap) => {
    Object.assign(e.dataset, { at, gap });
    e.before_ = before;
    return e;
  };
  const fitted = (e, min) => { e.dataset.fit = ""; if (min) e.dataset.min = min; return e; };

  // ---- the lobby -------------------------------------------------------------------------------------------------------

  // `parts` is what the menus lend: the deck of this window's player as a room shows it, and Ready
  function lobby(stage, layer0, parts) {
    const R = parts.room, view = R.view;
    const organiser = R.host, me = view.you == null ? null : view.seats[view.you];
    const all = view.seats.map((seat, i) => ({ seat, i })).filter((x) => x.seat.who === "person");
    const names = all.filter((x) => x.i !== view.you);
    const many = names.length > 15;
    // who only organises has the whole height for names; who plays has their deck below them
    const rows = me ? Math.ceil(names.length / 4) || 1 : many ? 8 : 5;
    const cols = me ? 4 : many ? 4 : 3;
    const wide = cols === 3 ? 460 : 345;
    const step = me ? (rows <= 5 ? 80 : 52) : many ? 62 : 92;
    const close = me ? rows > 5 : many;
    const y0 = me ? 148 : many ? 142 : 160;
    const crack = me ? 604 : many ? 724 : 678;
    const { layer } = slab(stage, crack, 48, Math.round((1440 * Math.max(1, names.length - 2)) / Math.max(2, names.length)));
    layer0?.remove();
    heading(layer, title(view.kind, view.format), view.serverName);
    layer.append(word(subtitle(view, all.length), 54, 100, "from"));
    names.forEach(({ seat, i }, n) => {
      const x = 60 + Math.floor(n / rows) * wide, y = y0 + (n % rows) * step, under = close ? 27 : 38;
      layer.append(fitted(word(seat.name, x, y, "lm-seatname won fr-seat srv-person" + (close ? " srv-close" : ""), { width: px(wide - 30), maxWidth: px(wide - 30) })));
      const w = seatWord(seat, view.kind, view.format);
      const said = word(w.text, x + 2, y + under, "status fr-status" + (close ? " srv-close" : "") + w.cls);
      if (seat.away && seat.away_for != null) running(said, (now) => awayWords(seat, view.sentAt, now));
      layer.append(said);
      if (organiser) {
        const r = button("Remove", x + (close ? 176 : 190), y + under - 7, "underlined slim srv-remove" + (close ? " srv-close" : ""), () => parts.run("room_remove", { seat: i }));
        r.setAttribute("aria-label", `Remove ${seat.name} from the game`);
        layer.append(behind(r, said, x + (close ? 176 : 190), 10));
      }
    });
    const start = () => {
      const s = startState(view);
      const b = billet("Start", 1130, me ? 748 : many ? 734 : 700, 290, 66, () => parts.run("room_start", {}));
      layer.append(s.start ? b : notYet(b));
      if (s.text) layer.append(right(s.text, 28, me ? 868 : many ? 848 : 814, "from"));
    };
    const code = (x, y) => {
      layer.append(word("code", x + 4, y, "from"));
      const written = fitted(word(Online.shortAddress(R.code), x, y + (many && !me ? 20 : 28), "room-code", { maxWidth: px(1416 - x), overflow: "hidden" }));
      layer.append(written);
      const b = button(R.copied ? "Copied" : "Copy", me ? x : x + 442, y + (me ? 96 : 42), "underlined" + (R.copied ? " on" : ""), parts.copy);
      b.setAttribute("aria-label", "Copy the code");
      layer.append(me ? b : behind(b, written, x + 442, 30));
    };
    if (me) {
      layer.append(el("div", "engraved you-name srv-you", { left: "22px", top: "636px" }, "You"));
      parts.deck(layer, { x: 340, y: 640, size: 144, name: { x: 520, y: 652 } });
      if (organiser) { code(956, 634); start(); }
      else if (!me.ready) { if (me.deck_ok && !parts.fault()) layer.append(billet("Ready", 1130, 710, 290, 66, () => parts.run("online_ready", { ready: true }))); }
      else {
        layer.append(right("waiting for the start", 28, 762, "waiting"));
        layer.append(button("Not ready", 1126, 808, "underlined slim", () => parts.run("online_ready", { ready: false }), { left: "auto", right: "28px" }));
      }
    } else {
      code(58, many ? 748 : 722);
      start();
    }
    layer.append(corner(R.closes ? "Close the tournament" : "Leave", parts.leave));
    if (parts.status) layer.append(word(parts.status, 300, 846, "ember small"));
    return layer;
  }

  // ---- the tournament --------------------------------------------------------------------------------------------------

  const nameOf = (t, i) => (i === t.you ? "You" : t.people[i]?.name ?? "");

  function steps(layer, at, t, shown, host) {
    const over = t.stage === "over", now = over ? -1 : t.rounds.length - 1;
    const xs = stepsAt(t.total, now);
    xs.forEach((x, i) => {
      const is = i === now, past = over || i < now;
      const b = el("button", "mword lm-round srv-round" + (is ? " now" : past ? " past" : "") + (shown === i && !is ? " shown" : ""), { left: px(x), top: px(at(x) + (is ? 20 : 26)), fontSize: px(is ? (t.total > 5 ? 38 : 46) : t.total > 5 ? 28 : 32), transform: `rotate(${-1.6 * window.Skin.lines.lean}deg)` }, is ? `Round ${i + 1} of ${t.total}` : `Round ${i + 1}`);
      if (i >= t.rounds.length) b.disabled = true;
      else {
        b.setAttribute("aria-pressed", shown === i || (shown == null && is));
        b.onclick = () => { own.shown = is || own.shown === i ? null : i; host.draw(); };
      }
      // up to the next one, with room between them
      b.dataset.max = (i + 1 < xs.length ? xs[i + 1] : 1430) - x - 20;
      layer.append(b);
    });
  }

  const watchButton = (t, table, x, y, host) => {
    const names = table.seats.map((s) => t.people[s]?.name ?? "");
    const b = el("button", "lm-link", { left: px(x), top: px(y - 1), fontSize: "19px" }, "Watch");
    b.setAttribute("aria-label", t.kind === "commander" ? `Watch the table of ${names.join(", ")}` : `Watch ${names.join(" against ")}`);
    b.onclick = () => host.invoke("tour_watch", { id: table.id, name: names[0] }).catch((e) => fail(host, e));
    return b;
  };

  const fail = (host, e) => { own.status = String(e); host.draw(); };

  // the tables of a round, but for this person's own in the round that is played
  function tables(layer, t, at, host) {
    const playing = at === t.rounds.length - 1 && t.stage !== "over";
    const mine = playing ? myTable(t) : -1;
    const list = (t.rounds[at] ?? []).map((table, n) => ({ table, n: n + 1 })).filter((x) => x.n - 1 !== mine || x.table.seats.length === 1);
    const commander = t.kind === "commander";
    const gone = (table) => (playing && !table.done && table.seats.length > 1 ? table.seats.find((s) => t.people[s]?.away && !t.people[s]?.left) : undefined);
    const layout = tablesLayout(list.length, commander, list.some((x) => gone(x.table) !== undefined));
    list.forEach(({ table, n }, i) => {
      const { x, y } = layout.at(i);
      if (table.seats.length === 1) {
        layer.append(word("bye", x, y, "lm-note srv-table"));
        layer.append(fitted(word(nameOf(t, table.seats[0]), x + 48, y + 26, "lm-seatname fr-match srv-name")));
        return;
      }
      const away = gone(table);
      const remove = (rx, ry) => {
        if (!t.host || !t.people[away].removable) return;
        const r = button(layout.dense ? "Remove" : "Remove from game", rx, ry, "underlined slim srv-remove-game", () => M().ask(`Remove ${t.people[away].name} from the tournament?`, "Remove", "Keep", () => host.invoke("tour_remove", { player: away }).catch((e) => fail(host, e))));
        r.setAttribute("aria-label", `Remove ${t.people[away].name} from the game`);
        layer.append(behind(r, clock, rx, 12));
      };
      let clock;
      layer.append(word(`Table ${n}`, x, y, "lm-note srv-table"));
      const since = (cls, ax, ay) => layer.append((clock = running(word("", ax, ay, cls), (now) => awayWords(t.people[away], t.sentAt, now))));
      if (away !== undefined && layout.dense) {
        since("ember small srv-gone", x + 84, y);
        remove(x + 176, y - 5);
      } else if (!table.done) layer.append(word("playing", x + 92, y, "lm-note srv-table srv-playing"));
      if (!table.done && table.id != null && mayWatch(t)) {
        const w = watchButton(t, table, x + (away !== undefined && layout.dense ? 250 : 182), y, host);
        const r = away !== undefined && layout.dense && layer.lastChild.classList.contains("srv-remove-game") ? layer.lastChild : null;
        layer.append(r ? behind(w, r, x + 250, 12) : w);
      }
      if (commander) {
        const most = Math.max(0, ...table.points);
        table.seats.forEach((s, k) => {
          const ry = y + layout.head + k * layout.row;
          const won = table.done && table.points[k] === most;
          layer.append(fitted(word(nameOf(t, s), x, ry, "lm-seatname fr-match srv-name" + (won ? " won" : "") + (s === t.you ? " me" : "") + (s === away ? " srv-isaway" : ""), { width: "250px" })));
          if (!table.done) return;
          const p = table.points[k] ?? 0;
          layer.append(stud(x + 262, ry - 1, 26, won, "lm-stud pts", window.Lead.points(p), String(p)));
        });
        return;
      }
      let row = y + 26;
      table.seats.forEach((s, side) => {
        const wins = table.wins[side] ?? 0, need = Math.floor(t.games / 2) + 1;
        for (let g = 0; g < need; g += 1) layer.append(stud(x + g * (need > 2 ? 15 : 20), row + 4, need > 2 ? 13 : 15, g < wins, "stud wins", g < wins ? "a game won" : "no game"));
        const won = table.done && wins > (table.wins[1 - side] ?? 0);
        layer.append(fitted(word(nameOf(t, s), x + 48, row, "lm-seatname fr-match srv-name" + (won ? " won" : "") + (s === t.you ? " me" : "") + (s === away && layout.dense ? " srv-isaway" : ""))));
        row += 26;
        if (away === s && !layout.dense) {
          since("ember small srv-gone", x + 48, row + 1);
          remove(x + 140, row - 4);
          row += 28;
        }
      });
    });
  }

  function standings(layer, t, host) {
    const over = t.stage === "over";
    const l = standingsLayout(t.standings.length, over);
    layer.append(word("standings", l.x, l.y - 32, "lm-note"));
    t.standings.forEach((s, i) => {
      const cx = l.x + Math.floor(i / l.rows) * l.wide, cy = l.y + (i % l.rows) * l.step, me = s.player === t.you ? " me" : "";
      const player = t.people[s.player] ?? {};
      layer.append(right(String(i + 1), 1440 - cx - 24, cy, "lm-stand rec srv-place" + me));
      layer.append(fitted(word(nameOf(t, s.player), cx + 36, cy, "lm-stand fr-stand" + me, { width: px(l.name), maxWidth: px(l.name) })));
      layer.append(right(String(s.points), 1440 - cx - l.points, cy, "lm-stand" + me));
      if (over) layer.append(word(record(s), cx + l.points + 24, cy, "lm-stand rec" + me));
      else if (stateWord(player)) layer.append(el("div", "fr-gone status ember", { left: px(cx + l.points + 14), top: px(cy + 2) }, stateWord(player)));
    });
  }

  // how wide what stands at `x` under the crack may be: up to the places of the standings
  const clear = (t, x) => standingsLayout(t.standings.length).x - 18 - x;

  // you, the card of your deck, whom you play, and the button that takes you there
  function yourMatch(layer, t, host, parts) {
    const table = current(t)[myTable(t)], foe = table.seats.find((s) => s !== t.you);
    const top = parts.top();
    if (top?.name) {
      const card = window.Table.card({ name: top.name, cost: top.cost, types: top.types, colors: top.colors, img: top.img }, 130, { x: 58, y: 604, turn: -4, upright: true, bare: true }, { layer, lit: new Map(), at: new Map(), picture: host.picture });
      card.classList.add("dk-card");
    } else layer.append(el("div", "unknown", { left: "58px", top: "604px", width: "130px", height: "182px", lineHeight: "182px", fontSize: "80px", transform: `rotate(${window.Table.turned(-4)}deg)` }, "?"));
    // the result stands where "Play" was; where the organiser's button took that place, it is said with the table
    const above = table.done && t.host && t.can_go_on ? `Table ${myTable(t) + 1}, ${result(table, t.you)} against` : `Table ${myTable(t) + 1}, against`;
    layer.append(fitted(word(above, 222, 592, "lm-note big srv-with", { width: px(clear(t, 222)) })));
    const name = t.people[foe]?.name ?? "";
    layer.append(fitted(el("div", "engraved lm-me fr-foe srv-foe", { left: "218px", top: "628px", width: px(standingsLayout(t.standings.length).cols > 2 ? 224 : 390), fontSize: "84px", lineHeight: "1.1" }, name), 18));
  }

  // your table in a Commander tournament: the commander of everybody at it
  function yourTable(layer, t, host) {
    const table = current(t)[myTable(t)];
    const others = table.seats.filter((s) => s !== t.you).map((s) => t.people[s]?.name ?? "");
    const tight = standingsLayout(t.standings.length).cols > 2;
    const list = others.length > 1 ? `${others.slice(0, -1).join(", ")} and ${others[others.length - 1]}` : others.join("");
    layer.append(fitted(word(`Table ${myTable(t) + 1}, with ${list}`, 62, 550, "lm-note big srv-with", { width: px(tight ? 390 : 560) }), 18));
    const step = tight ? 96 : 136, size = tight ? 80 : 104;
    [t.you, ...table.seats.filter((s) => s !== t.you)].forEach((s, i) => {
      const x = 66 + i * step;
      const cards = t.people[s]?.commanders ?? [];
      cards.forEach((card, j) => {
        const e = window.Table.card({ name: card, cost: "", types: "Legendary Creature", colors: "", img: `c|${card}|` }, size, { x: x + j * 26, y: 592 + j * 12, turn: -3 + i * 2 + j * 5, upright: true, bare: true }, { layer, lit: new Map(), at: new Map(), picture: host.picture });
        e.classList.add("dk-card");
      });
      // once the table is over: what each got
      if (table.done) {
        const points = table.points[table.seats.indexOf(s)] ?? 0;
        const won = points === Math.max(0, ...table.points);
        layer.append(stud(x + size - 22, 592 + Math.round(size * 1.4) - 22, 30, won, "lm-stud pts srv-mine", window.Lead.points(points), String(points)));
      }
      layer.append(fitted(el("div", `${s === t.you ? "engraved" : "mword"} lm-tablename srv-seated`, { left: px(x), top: "746px", width: px(step - 8) }, nameOf(t, s)), 18));
    });
  }

  // where the button of the round is, under this person's match
  function yours(layer, t, host, parts) {
    const state = myState(t), commander = t.kind === "commander";
    const on = state === "play" || state === "done";
    if (on && commander) yourTable(layer, t, host);
    else if (on) yourMatch(layer, t, host, parts);
    const at = commander ? { x: 196, y: 768, w: 260, size: 66 } : on ? { x: 220, y: 710, w: 260, size: 78 } : { x: 60, y: 660, w: 320, size: 66 };
    const next = () => billet("Next round", on ? at.x : 60, on ? at.y : 660, Math.min(320, clear(t, on ? at.x : 60)), 66, () => host.invoke("tour_next").catch((e) => fail(host, e)), true);
    if (state === "play") {
      layer.append(billet("Play", at.x, at.y, Math.min(at.w, clear(t, at.x)), at.size, parts.play, true));
      return;
    }
    if (state === "bye") layer.append(word("You have a bye this round", 62, 600, "lm-note big"));
    const goOn = t.host && t.can_go_on;
    const said = (text, x, y) => layer.append(fitted(word(text, x, y, "lm-note big srv-with", { width: px(clear(t, x)) })));
    if (state === "done" && !commander && !goOn) said(result(current(t)[myTable(t)], t.you), 222, 730);
    if (state === "out") layer.append(word("you are out of the tournament", 62, 600, "lm-note big"));
    const words = doneWords(t);
    if (state === "organise") {
      if (words) layer.append(word(words, 62, 600, "lm-note big"));
      const b = next();
      layer.append(t.can_go_on ? b : notYet(b));
      return;
    }
    if (goOn) layer.append(next());
    else if (words) said(words, on ? (commander ? 62 : 222) : 62, on ? (commander ? 790 : 770) : 660);
  }

  function end(layer, t, at, host) {
    const winner = t.standings[0];
    if (own.shown == null && winner) {
      layer.append(el("div", "mword lm-note big srv-mid", { left: "0px", top: "142px" }, "winner"));
      const name = t.people[winner.player]?.name ?? "";
      layer.append(fitted(el("div", "engraved lm-me srv-mid", { left: "120px", top: "188px", width: "1200px", fontSize: "150px", lineHeight: "1.2" }, name)));
    } else if (own.shown != null) tables(layer, t, own.shown, host);
    const place = t.standings.findIndex((s) => s.player === t.you) + 1;
    if (place) {
      layer.append(el("div", "engraved lm-me", { left: "62px", top: "600px", fontSize: "84px" }, ordinal(place)));
      layer.append(word(`of ${t.standings.length}`, 68, 704, "lm-note big"));
    }
  }

  // the rounds and the end; `parts`: what the menus lend (`top`, `play`, `leave`, `server`)
  function rounds(stage, host, parts) {
    const t = own.state;
    const over = t.stage === "over";
    const now = t.rounds.length - 1;
    const shown = own.shown != null && own.shown < t.rounds.length && (over || own.shown !== now) ? own.shown : null;
    own.shown = shown;
    const xs = stepsAt(t.total, over ? -1 : now);
    const { layer, at } = slab(stage, 470, 40, over ? 1500 : (xs[Math.max(0, now)] ?? 60) + 200);
    heading(layer, title(t.kind, t.format), null);
    const time = timeWords(t, Date.now());
    if (time) layer.append(running(right("", 32, 40, "fr-clock lm-note"), (n) => timeWords(t, n)));
    else if (t.serverName) layer.append(right(t.serverName, 32, 44, "from srv-at"));
    steps(layer, at, t, shown, host);
    if (over) end(layer, t, at, host);
    else {
      tables(layer, t, shown ?? now, host);
      yours(layer, t, host, parts);
    }
    standings(layer, t, host);
    if (over) {
      layer.append(billet("Done", 60, 726, 240, 70, parts.done, true));
      layer.append(corner(t.you == null && t.host ? "Close the tournament" : "Leave", t.you == null && t.host ? parts.close : parts.done));
    } else layer.append(corner(t.you == null && t.host ? "Close the tournament" : "Leave", parts.leave));
    if (own.status) layer.append(word(own.status, 300, 846, "ember small"));
  }

  // ---- what the menus and the window call ------------------------------------------------------------------------------

  const redraw = (stage) => {
    shrink(stage);
    document.fonts.ready.then(() => shrink(stage));
  };

  window.Tour = {
    ...api,
    fit: redraw,
    get state() { return own.state; },
    get wantTable() { return own.wantTable; },
    set wantTable(v) { own.wantTable = v; },
    lobby: (stage, layer0, parts) => { lobby(stage, layer0, parts); redraw(stage); },
    draw: (stage, host, parts) => {
      stage.replaceChildren();
      if (!own.state) {
        const layer = el("div", "layer menus");
        stage.append(window.Steel(window.Skin.slab()), layer);
        stage.firstChild.classList.add("svg-layer");
        layer.append(word("Starting", 60, 400, "engraved busy"), corner("Leave", parts.leave));
        return;
      }
      rounds(stage, host, parts);
      redraw(stage);
    },
    // the app says how it is: whether another round (or tournament) has begun since what was said before
    told: (state) => {
      const before = own.state;
      const another = !before || before.serial !== state.serial || before.rounds.length !== state.rounds.length;
      own.state = state;
      if (another) { own.shown = null; own.status = ""; }
      return another;
    },
    forget: () => Object.assign(own, { state: null, shown: null, status: "", wantTable: false }),
    tick,
    running,
  };
})();
