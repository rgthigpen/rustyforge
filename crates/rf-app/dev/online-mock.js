// What the app answers to online play, and the rooms it would tell, for looking at the screens without it:
// `?menu&online=start` the screen of the code (`&code=K7MQ2XRD4B`, `&err=No table has that code`, `&saved` for a table to go back
// to, `&busy=join`), and a room: `&online=room|full|duel|comp|guest|bad|ready|between|long` (the host's table with a friend
// who is not ready, with the table full, a duel, computers in the seats; a guest's, with a deck that does not fit, who is
// ready; between two games; four players with 24-character names). At the table (`?f=four-003-t7-priority`):
// `&online=away` (Mara is away; `&host` for the host's window), `&online=cut` (your connection) and `&online=gone`.
// `&claude` has Claude in the computers' seats of a room, and `&publiclists` public decklists.
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const mode = params.get("online");
  if (!mode) return;
  const seat = (who, o = {}) => ({ name: "", who, ready: false, deck_ok: false, away: false, ai: null, ...o });
  const person = (name, o = {}) => seat("person", { name, deck_ok: true, ...o });
  const view = (kind, seats, you, o = {}) => ({ kind, format: "Any", games: 1, played: 0, wins: seats.map(() => 0), phase: "lobby", seats, you, ...o });
  const long = "Abcdefghijklmnopqrstuvwx";
  const ROOMS = {
    room: [true, view("commander", [person("Robin", { ready: true }), person("Mara", { ready: true }), person("Theo"), seat("open")], 0)],
    full: [true, view("commander", [person("Robin", { ready: true }), person("Mara", { ready: true }), person("Theo", { ready: true }), seat("open")], 0)],
    duel: [true, view("duel", [person("Robin", { ready: true }), person("Theo", { ready: true })], 0, { format: "Modern" })],
    comp: [true, view("commander", [person("Robin", { ready: true }), person("Mara", { ready: true }), seat("computer", { name: "Ada", ready: true, deck_ok: true, ai: "Simple" }), seat("nobody")], 0)],
    guest: [false, view("commander", [person("Robin", { ready: true }), person("Theo", { ready: true }), seat("computer", { name: "Ada", ready: true, deck_ok: true, ai: "Simple" }), person("Guest", { ready: false })], 3)],
    bad: [false, view("commander", [person("Robin", { ready: true }), person("Theo", { ready: true }), seat("computer", { name: "Ada", ready: true, deck_ok: true, ai: "Simple" }), person("Guest", { deck_ok: false })], 3)],
    ready: [false, view("commander", [person("Robin", { ready: true }), person("Theo", { ready: true }), seat("computer", { name: "Ada", ready: true, deck_ok: true, ai: "Simple" }), person("Guest", { ready: true })], 3)],
    between: [false, view("duel", [person("Mara", { ready: true }), person("Guest")], 1, { games: 3, played: 1, wins: [1, 0], phase: "between" })],
    long: [true, view("commander", [person(long, { ready: true }), person(long.toUpperCase(), { ready: true }), person(`${long.slice(0, 20)}ZZZZ`), seat("person", { name: `${long.slice(0, 22)}!!`, away: true, deck_ok: true })], 0, { wins: [1, 0, 0, 0] })],
  };
  const SAVED = { table: "Mara", kind: "commander", turn: 9 };
  window.__online = async (cmd) => {
    if (cmd === "online_saved") return params.has("saved") ? SAVED : null;
    if (cmd === "online_join" || cmd === "online_rejoin") {
      if (params.get("err")) throw params.get("err");
      await new Promise(() => {});
    }
    if (cmd === "online_host") await new Promise(() => {});
    return null;
  };
  const when = async (ok) => { while (!ok()) await new Promise((r) => setTimeout(r, 50)); };
  (async () => {
    await when(() => window.Menus?.state.catalog && window.__listen?.ask);
    const M = window.Menus;
    if (mode === "start") {
      if (params.has("name")) M.state.settings.name = params.get("name");
      M.room.open();
      Object.assign(M.state.online, { code: (params.get("code") ?? "").toUpperCase(), error: params.get("err") ?? "", busy: params.get("busy") });
      M.host().draw();
      return;
    }
    const [host, v] = ROOMS[mode] ?? [];
    if (v) {
      if (params.has("kind")) v.kind = params.get("kind");
      if (params.has("claude")) for (const s of v.seats) if (s.who === "computer") s.ai = "Claude";
      v.open_lists = params.has("publiclists");
      M.room.resume(v, { host, code: "K7MQ2XRD4B", table: "Robin" });
      if (mode === "bad") M.room.verdict({ ok: false, short: "Not a Commander deck", long: "" });
      if (params.has("copied")) { M.state.room.copied = true; M.host().draw(); }
      return;
    }
    // at the table
    const a = await fetch("fixtures/four-003-t7-priority.json").then((r) => r.json());
    const board = a.board;
    M.room.resume(view("commander", board.players.map((p) => person(p.name, { ready: true })), board.me, { phase: "playing" }), { host: params.has("host"), code: "K7MQ2XRD4B", table: "Robin" });
    const away = mode === "away" ? [2] : [];
    window.__listen.watch({ payload: { board, waiting: mode === "away" ? { id: 2, name: board.players[2].name } : null, away } });
    if (mode === "cut") window.__listen.link({ payload: "away" });
    if (mode === "gone") window.__listen.gone({ payload: { why: params.get("why") ?? "closed", table: "Robin" } });
  })();
})();
