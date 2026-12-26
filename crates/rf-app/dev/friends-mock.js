// Draft and sealed with friends, as the window would be told it: a mock-up, nothing of it comes from the app yet.
//
// WHAT THE SCREENS NEED (seats are counted round the table; `you` is the reader's seat, never assumed to be 0):
//   catalog          `draftOnline: true` shows "Draft or sealed" on the screen of the code.
//   online_host_limited { draft, product, packs, pod }   opens the room (the start screen's choice; `pod` = seats).
//   room (the `room` event)  as for a game, with `limited: { kind: "draft"|"sealed", name, packs, pickSeconds (0: none),
//                    pack: { id, code, name, art, kind, own } }`; `seats` holds 2 to 8. Host: room_seat (computer,
//                    nobody, open), room_remove, room_start, room_pick_time { seconds }; guests: online_ready.
//   draft view       as offline, plus `you`, `host`, `people: [{ name, packs (waiting in front of them), away, left }]`,
//                    `timeLeft` (seconds for this pick, null without a limit), and with an empty `pack` `waitingFor`
//                    (the seat whose pick you wait for).
//   limited (event)  `{ online: true, id, phase: "draft"|"build"|"rounds"|"over", playing, begins, watch_over }`: sent when
//                    anything changes; the window asks limited_open for the view. `begins`: your match has started and
//                    the table takes over. `watch_over`: the match you watched is over.
//                    limited_remove { id, seat }: the host takes somebody who is away out.
//   build data       as offline, plus `you`, `host`, `people: [{ name, ready, away, left }]`, `ready` (you said so).
//                    limited_ready answers the same event still in `phase: "build"` with `people` until all are ready,
//                    then the rounds. limited_unready { id } takes it back.
//   rounds view      as offline, plus `online: true`, `you`, `host`, `left: [seats]`, `away: [seats]`, `ready` (you),
//                    `readySeats: [seats]` (computers as soon as they are done) and `waitingName` (somebody who is not
//                    ready); each match may have `watch: true`;
//                    `mine.foe` is a seat, `mine.wins` is [yours, theirs], `waiting` counts the matches still played.
//                    limited_watch { id, a, b }, limited_unwatch { id }.
//   between rounds   `between: true` in the build data. Whoever is done with their match may change the deck and say Ready, also while others still play.
//                    limited_next (Ready here) and limited_ready (Ready in the deck) both answer the rounds view;
//                    limited_unready answers it too. The app takes the readiness back when limited_build opens the deck.
//                    The next round starts, and its matches open, once every match is over and every seat that has not
//                    left is ready. Nobody is skipped: the host can take out somebody who is away. The deck is fixed
//                    from then until the match is over.
//   watch (event)    `{ board, waiting: null, watching: { id } }`: the board with seat `board.me` at the bottom, every
//                    hand only its number (`hand`, `hand_cards` empty; the window draws that many backs), no `me` on any
//                    player.
//   reload           room_state answers the room (with `host`, `code`, `table`), limited_current the `limited` payload.
//
// `?menu&friends=start|online|room|guest|pick|waiting|build|readied|rounds|ready|change|next|over`, and `?f=two-006-t8-priority&friends=watch`.
// `&seats=2..8`, `&long` (24-character names), `&sealed`, `&host` (the host's window), `&limit=60`, and `&commander`
// (a Commander draft's picks and deck).
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const mode = params.get("friends");
  if (!mode) return;
  const N = Math.max(2, Math.min(8, +(params.get("seats") ?? 8)));
  const LONG = "Abcdefghijklmnopqrstuvw";
  const NAMES = ["Robin", "Mara", "Theo", "Juniper", "Sam", "Priya", "Alexander", "Wen"].map((n, i) => (params.has("long") ? `${LONG.slice(0, 23)}${i}` : n));
  const SEALED = params.has("sealed");
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const when = async (ok) => { while (!ok()) await sleep(50); };
  const M = () => window.Menus;
  const home = () => fetch("limited/home.json").then((r) => r.json());

  // ---- the room ---------------------------------------------------------------------------------------------------
  async function room(isHost) {
    const h = await home();
    const p = h.products.find((x) => x.code === "BLB") ?? h.products.find((x) => x.kind === "set" && x.draft);
    const you = isHost ? 0 : Math.min(2, N - 1);
    const seat = (who, o = {}) => ({ name: "", who, ready: false, deck_ok: who !== "open", away: false, ai: null, ...o });
    const seats = NAMES.slice(0, N).map((name, i) => seat("person", { name, ready: i !== 3 }));
    // the last seats of a full table: one open, one computer
    if (N >= 7) seats[N - 1] = seat("open");
    if (N >= 6) seats[N - 2] = seat("computer", { name: "Ada", ready: true });
    if (N >= 5) seats[4] = seat("person", { name: NAMES[4], away: true });
    if (!isHost) seats[you].ready = false;
    if (params.has("start")) seats.forEach((s, i) => Object.assign(s, seat("person", { name: NAMES[i], ready: true })));
    return {
      kind: "duel", format: "Any", games: 3, played: 0, wins: seats.map(() => 0), phase: "lobby", seats, you,
      limited: { kind: SEALED ? "sealed" : "draft", name: p.name, packs: SEALED ? 6 : 3, pickSeconds: +(params.get("limit") ?? 0), pack: p },
    };
  }

  // ---- the draft --------------------------------------------------------------------------------------------------
  const hostSide = () => params.has("host");
  function people() {
    const packs = [1, 0, 3, 1, 0, 1, 0, 2];
    return NAMES.slice(0, N).map((name, i) => ({ name, packs: packs[i], away: i === 2 && N > 2, left: i === 6 }));
  }
  function draftPeople(v) {
    const p = people();
    if (mode === "waiting") { p[0].packs = 0; p[1].packs = Math.max(p[1].packs, 1); }
    const you = 0;
    Object.assign(v, { you, host: hostSide(), people: p, timeLeft: params.has("limit") ? +params.get("limit") : null, seats: p.map((x) => x.name) });
    if (mode === "waiting") Object.assign(v, { pack: [], waitingFor: N - 1 });
    return v;
  }

  // ---- building ---------------------------------------------------------------------------------------------------
  const builders = (mine) => NAMES.slice(0, N).map((name, i) => ({ name, ready: i === 0 ? mine : [1, 3, 5].includes(i), away: i === 2 && N > 2, left: i === 6 }));

  // ---- the rounds -------------------------------------------------------------------------------------------------
  async function rounds(next) {
    const all = await fetch("limited/rounds.json").then((r) => r.json());
    const pod = N >= 8 ? 8 : N >= 5 ? 5 : 2;
    const v = structuredClone(all[`${pod}-2`]);
    const seats = v.seats.length;
    v.seats = v.seats.map((n, i) => NAMES[i] ?? n);
    v.standings.forEach((s) => { s.name = v.seats[s.seat]; });
    Object.assign(v, { online: true, you: 0, away: [], left: [], ready: false, waitingName: "", host: hostSide(), readySeats: [] });
    const now = v.rounds[v.round - 1].matches;
    const own = now.find((x) => x.a === 0 || x.b === 0);
    now.forEach((x, k) => {
      if (x === own) return;
      // one match is over, the others run and can be watched
      Object.assign(x, { done: false, wins: k === 2 ? [1, 0] : [0, 1], watch: true });
    });
    const gone = now[now.length - 1];
    if (seats > 4 && gone !== own && gone.b != null) { v.left = [gone.b]; Object.assign(gone, { done: true, watch: false, wins: [2, 0] }); }
    if (!next && own) {
      const flip = own.b === 0;
      Object.assign(own, { done: true, wins: flip ? [1, 2] : [2, 1] });
      Object.assign(v.mine, { done: true, wins: [2, 1] });
    }
    if (mode === "ready") now.forEach((x) => { if (!x.done && x !== own) Object.assign(x, { done: true, watch: false, wins: [2, 1] }); });
    v.waiting = now.filter((x) => !x.done && x !== own).length;
    if (mode === "over") return Object.assign(v, { over: true, waiting: 0 });
    if (!next) {
      const done = now.filter((x) => x.done || x.b == null).flatMap((x) => [x.a, x.b]).filter((s) => s > 0 && !v.left.includes(s));
      if (seats > 2) { v.away = [done.at(-1)]; done.pop(); }
      v.readySeats = done.filter((s) => s !== 1);
      if (mode === "ready") Object.assign(v, { ready: true, readySeats: [0, ...v.readySeats], waitingName: v.seats[1] });
    }
    return v;
  }

  // ---- what the window asks ---------------------------------------------------------------------------------------
  const offline = window.__limited;
  window.__limited = async (cmd, args) => {
    if (cmd === "limited_watch") { watch(); return null; }
    if (cmd === "limited_unwatch") return null;
    if (cmd === "limited_rounds") return rounds(mode === "next");
    const between = ["rounds", "ready", "change"].includes(mode);
    if (cmd === "limited_next" || (between && cmd === "limited_ready")) {
      const v = await rounds(false);
      return Object.assign(v, { ready: true, readySeats: [...new Set([0, ...v.readySeats])], waitingName: NAMES[1] });
    }
    if (cmd === "limited_unready" && between) {
      const v = await rounds(false);
      return Object.assign(v, { ready: false, readySeats: v.readySeats.filter((s) => s !== 0) });
    }
    if (cmd === "limited_unready") return { people: builders(false) };
    const r = await offline(cmd, args);
    if (cmd === "limited_build" && between) {
      const v = await rounds(false);
      const people = v.seats.map((name, i) => ({ name, ready: v.readySeats.includes(i), away: v.away.includes(i), left: v.left.includes(i) }));
      return Object.assign(r, { you: 0, people, ready: false, between: true });
    }
    if (cmd === "limited_build") return Object.assign(r, { you: 0, host: hostSide(), people: builders(false), ready: false });
    if (cmd === "limited_ready") return { phase: "build", people: builders(true) };
    if (cmd === "limited_pick" && r?.phase === "draft") return draftPeople(r);
    return r;
  };
  const online = window.__online;
  window.__online = async (cmd, args) => {
    if (cmd === "online_host_limited") {
      const v = await room(true);
      setTimeout(() => M().room.resume(v, { host: true, code: "K7MQ2XRD4B", table: NAMES[0] }), 50);
      return "K7MQ2XRD4B";
    }
    return online?.(cmd, args);
  };

  async function watch() {
    const a = await fetch("fixtures/two-006-t8-priority.json").then((r) => r.json());
    const board = structuredClone(a.board);
    board.players.forEach((p, i) => {
      p.name = NAMES[i + 1] ?? NAMES[i];
      p.me = false;
      if (p.hand_cards?.length || i === board.me) {
        p.hand_cards = Array.from({ length: p.hand }, (_, k) => ({ id: 90000 + i * 100 + k, hidden: true }));
      }
      p.seen = [];
      p.shown = [];
    });
    window.__listen.watch({ payload: { board, waiting: null, watching: { id: "draft-1" } } });
  }

  (async () => {
    await when(() => M()?.state.catalog && window.__listen?.ask);
    if (mode === "watch") { await sleep(300); await watch(); return; }
    if (mode === "online") { M().room.open(); return; }
    if (mode === "start") { window.Limited.open(M().host(), true); return; }
    if (mode === "room" || mode === "guest") {
      const isHost = mode === "room";
      M().room.resume(await room(isHost), { host: isHost, code: "K7MQ2XRD4B", table: NAMES[0] });
      return;
    }
    window.Menus.limited();
    if (mode === "pick" || mode === "waiting") {
      if (params.has("commander")) { window.Limited.enter(draftPeople(await offline("limited_open", { id: "cdraft-1" }))); return; }
      await offline("limited_start", { draft: true, pod: N });
      // some picks in, so that there is something of your own
      for (let i = 0; i < 4; i++) await offline("limited_pick", { index: 0 });
      window.Limited.enter(draftPeople(await offline("limited_open", { id: "draft-1" })));
    } else if (mode === "build" || mode === "readied") {
      window.Limited.enter({ phase: "build", id: params.has("commander") ? "cdraft-1" : "sealed-1", name: "Bloomburrow", kind: "sealed" });
      await when(() => window.Decks.state.lim?.kind === "build" && window.Decks.state.view);
      const click = (t) => [...document.querySelectorAll("#stage button")].find((b) => b.textContent.trim() === t)?.click();
      await sleep(300);
      click("Build it for me");
      if (mode === "readied") { await sleep(900); click("Ready"); }
    } else {
      window.Limited.enter(await rounds(mode === "next"));
      if (mode === "change") { await sleep(300); [...document.querySelectorAll("#stage button")].find((b) => b.textContent.trim() === "Change deck")?.click(); await sleep(900); [...document.querySelectorAll("#stage button")].find((b) => b.textContent.trim() === "Build it for me")?.click(); }
    }
  })();
})();
