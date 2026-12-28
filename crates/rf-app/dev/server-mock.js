// What the app answers and says at a RustyForge server, for looking at those screens without one: `?menu&server=<screen>`
//   where, add, change, join, joinnew   the screen of online play: where a table is opened, adding a server, changing one,
//                                       a pasted address (`&many`: twenty servers with long names; `&err=Wrong password`)
//   room, guest                         the room of a table on the server
//   setup                               opening a tournament (`&commander`)
//   people, people32, lobby, hosting    before the start: seen by an organiser who does not play; by a player; by an
//                                       organiser who plays (`&long`: names of 24 letters; `&n=32`; `&commander`)
//   round, round32, commander           a round seen by a player (`commanderdone`: their table is over); `timeover`, `done`, `bye`, `host` (an organiser who plays)
//   organiser, alldone                  the same for an organiser who does not play
//   end                                 the final standings; `&n=32`, `&rounds=7&at=6` for those with rounds (`&organise`: seen by who only organised)
// At the table (`?f=four-003-t7-priority&server=away&for=312`): somebody has been away that long, and may be taken out
// after five minutes; `?f=two-006-t8-priority&server=turns`: the time of a tournament's round is over.
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const mode = params.get("server");
  if (!mode) return;
  const long = params.has("long");
  const CODE = "K7MQ2XRD4B";
  const KEY = "7D2QH9XKM4WZB6T3VNC8RJ5PAEG0SFY1D4QK7HMR2T8XWB3CNJ6P";
  const SERVER_ADDRESS = `RFS1${KEY}8GY4FZ`;
  const ADDRESS = `RFS1${KEY}${CODE}4HQ9TV`;
  const SERVER = long ? "The Friday night server!" : "Friday server";

  let list = [{ name: SERVER, address: SERVER_ADDRESS, password: true }];
  if (params.has("many")) for (let i = 1; i < 20; i += 1) list.push({ name: `Somebody's long server ${i}`.slice(0, 24), address: `RFS1${String(i).padStart(2, "0")}${KEY.slice(2)}8GY4FZ`, password: true });
  if (mode === "joinnew" || mode === "add") list = [];
  let chosen = list[0]?.address ?? null;
  const servers = () => ({ list, chosen });
  let tour = null;

  window.__server = async (cmd, args) => {
    if (cmd === "servers") return servers();
    if (cmd === "server_choose") { chosen = args.address; return servers(); }
    if (cmd === "server_forget") { list = list.filter((s) => s.address !== args.address); return servers(); }
    if (cmd === "server_save") {
      if (!args.name.trim()) throw "Give the server a name";
      const known = list.find((s) => s.address === args.old);
      list = [...list.filter((s) => s !== known), { name: args.name, address: args.address, password: true }];
      chosen = args.address;
      return servers();
    }
    if (cmd === "online_saved") return mode === "where" ? { table: "Mara", kind: "commander", turn: 9 } : null;
    if (cmd === "copy_code" || cmd === "paste_code") return null;
    if (cmd === "online_join" || cmd === "online_host") {
      if (params.get("err")) throw params.get("err");
      await new Promise(() => {});
    }
    if (cmd === "tour_current") return tour;
    if (/^(tour_|room_)/.test(cmd)) return null;
    return undefined;
  };

  // ---- who plays -----------------------------------------------------------------------------------------------------
  const NAMES = ["Robin", "Juniper", "Mia", "Bartholomew Featherstone", "Priya", "Theo", "Mara", "Wen", "Ines", "Tobias", "Noor", "Sam", "Hal"];
  const MORE = ["Alexander", "Beatrix", "Cormac", "Dahlia", "Emeric", "Fen", "Greta", "Hollis", "Isolde", "Jasper", "Kit", "Lorcan", "Maren", "Nils", "Odette", "Percival", "Quill", "Rosalind", "Stellan"];
  const stretched = (name, i) => (long ? `${name}Abcdefghijklmnopqrstuvwx`.slice(0, i % 2 ? 24 : 23) + (i % 2 ? "" : "W") : name);
  const everybody = (n) => [...NAMES, ...MORE, "Ulla"].slice(0, n).map(stretched);
  const seat = (who, o = {}) => ({ name: "", who, ready: false, deck_ok: false, away: false, ai: null, ...o });
  const person = (name, o = {}) => seat("person", { name, deck_ok: true, ...o });
  const room = (seats, you, o = {}) => ({
    kind: "duel", format: "Modern", games: 3, played: 0, wins: seats.map(() => 0), phase: "lobby", seats, you,
    server: true, yours: false, code: ADDRESS, serverName: SERVER, sentAt: Date.now(), ...o,
  });

  // ---- the lobby ------------------------------------------------------------------------------------------------------
  function lobby(n, you, yours, commander) {
    const many = n > 15;
    const seats = everybody(n).map((name, i) => person(name, { ready: true }));
    Object.assign(seats[7 % n], { ready: false, deck_ok: false });
    const bad = many ? 29 : 11;
    if (bad < n) Object.assign(seats[bad], { ready: false, deck_ok: false, deck_bad: true });
    if (you != null) Object.assign(seats[you], { ready: mode === "lobby" && params.has("ready"), deck_ok: true, deck_bad: false });
    if (params.has("away")) Object.assign(seats[2], { away: true, away_for: 372, removable: true });
    return room(seats, you, {
      yours, kind: commander ? "commander" : "duel", format: commander ? "Any" : "Modern", games: commander ? 1 : 3,
      tour: { rounds: 0, rounds_now: many ? 5 : 4, minutes: 50, started: false },
    });
  }

  // ---- the rounds -----------------------------------------------------------------------------------------------------
  // the tables of a round by name, to the state the server says
  function state(names, you, rounds, o = {}) {
    const at = (name) => names.indexOf(name);
    const table = (t, i) => (t.bye
      ? { seats: [at(t.bye)], wins: [0], points: [], done: true }
      : { ...(t.playing && { id: i + 1 }), seats: t.seats.map(at), wins: t.wins ?? t.seats.map(() => 0), points: t.points ?? [], done: !t.playing });
    return {
      serial: 1, stage: "rounds", kind: "duel", format: "Modern", games: 3, total: 4, you: you == null ? null : at(you), host: false,
      people: names.map((name) => ({ name, away: false, removable: false, left: false, commanders: [] })),
      rounds: rounds.map((r) => r.map(table)), standings: [], time_left: 1930, time_over: false, can_go_on: false,
      sentAt: Date.now(), serverName: SERVER, ...o,
    };
  }
  // 3 for a match won, 1 for a draw, 3 for a bye
  function scored(t, base) {
    const at = t.people.map((p, i) => ({ player: i, points: base?.[p.name] ?? 0, won: 0, lost: 0, drawn: 0 }));
    t.rounds.forEach((r) => r.forEach((x) => {
      if (!x.done) return;
      if (x.seats.length === 1) { at[x.seats[0]].points += 3; at[x.seats[0]].won += 1; return; }
      const [a, b] = x.wins;
      x.seats.forEach((s, k) => {
        if (a === b) { at[s].points += 1; at[s].drawn += 1; } else if ((a > b) === !k) { at[s].points += 3; at[s].won += 1; } else at[s].lost += 1;
      });
    }));
    return at.sort((a, b) => b.points - a.points);
  }

  // The second round of thirteen: after the first, seven have 3 points (one of them by a bye) and six have none
  function thirteen(you, o = {}) {
    const names = everybody(13);
    const n = (name) => names[NAMES.indexOf(name)];
    const me = you ?? n("Robin");
    const first = [["Juniper", "Hal"], ["Priya", "Mara"], ["Bartholomew Featherstone", "Tobias"], ["Robin", "Noor"], ["Mia", "Sam"], ["Theo", "Ines"]]
      .map(([a, b]) => ({ seats: [n(a), n(b)], wins: [2, 0] }));
    first.push({ bye: n("Wen") });
    const now = !o.all;
    const second = [
      { seats: [n("Juniper"), n("Priya")], wins: now ? [1, 1] : [2, 1], playing: now },
      { seats: [n("Bartholomew Featherstone"), n("Theo")], wins: [2, 0] },
      { seats: [me, n("Mia")], wins: o.mine ?? (now ? [0, 1] : [0, 2]), playing: o.mine ? false : now },
      { seats: [n("Wen"), n("Ines")], wins: now ? [1, 0] : [2, 0], playing: now },
      { seats: [n("Hal"), n("Mara")], wins: [1, 2] },
      { seats: [n("Tobias"), n("Noor")], wins: now ? [0, 0] : [2, 1], playing: now },
      { bye: n("Sam") },
    ];
    if (o.bye) { second[2] = { seats: [n("Sam"), n("Mia")], wins: [0, 1], playing: true }; second[6] = { bye: me }; }
    const t = state(names, you, [first, second], o.state);
    t.standings = scored(t);
    return t;
  }

  // `o.all`: every match is over; `o.mine`: this person's is; `o.nobody`: seen by who does not play
  function thirtyTwo(o = {}) {
    const names = everybody(32);
    const me = names[0];
    const others = names.slice(1).filter((x) => x !== names[2]);
    const won = others.slice(0, 14), lost = others.slice(14);
    const results = [[[1, 1], true], [[2, 0]], [[1, 0], true], [[1, 2]], [[0, 0], true], [[2, 1]], [[0, 1], true]];
    const second = [];
    let w = 0, l = 0;
    for (let k = 1; k <= 16; k += 1) {
      if (k === 3) { second.push({ seats: [me, names[2]], wins: o.mine ?? (o.all ? [1, 2] : [0, 1]), playing: !o.mine && !o.all }); continue; }
      const seats = k <= 8 ? [won[w++], won[w++]] : [lost[l++], lost[l++]];
      const [wins, playing] = results[k % results.length];
      second.push({ seats, wins: o.all && playing ? [2, 1] : wins, playing: !o.all && !!playing });
    }
    const t = state(names, o.nobody ? null : me, [second], { total: 5, ...o.state });
    t.rounds = [[], t.rounds[0]];
    t.standings = scored(t, Object.fromEntries([me, names[2], ...won].map((x) => [x, 3])));
    const open = t.rounds[1].find((x) => !x.done && x.seats[0] > 8);
    if (open) Object.assign(t.people[open.seats[0]], { away: true, away_for: 372, removable: true });
    const over = t.rounds[1].find((x) => x.done && x.seats[0] > 8);
    t.people[over.seats[over.wins[0] > over.wins[1] ? 1 : 0]].left = true;
    return t;
  }

  function commander() {
    const names = everybody(13);
    const n = (name) => names[NAMES.indexOf(name)];
    const me = n("Robin");
    const at = (seats, points) => ({ seats: seats.map(n), points, playing: !points });
    const second = [at(["Juniper", "Mia", "Bartholomew Featherstone"], [1, 2, 0]), at(["Robin", "Theo", "Priya", "Wen"]), at(["Ines", "Hal", "Mara"]), at(["Tobias", "Noor", "Sam"], [1, 0, 2])];
    const t = state(names, me, [second], { kind: "commander", format: "Any", games: 1, total: 3, time_left: 2485 });
    t.rounds = [[], t.rounds[0]];
    const base = { Juniper: 3, Mia: 2, Theo: 2, Priya: 2, "Bartholomew Featherstone": 2, Robin: 1, Wen: 1, Ines: 1, Hal: 1 };
    t.standings = t.people.map((p, i) => {
      let points = base[NAMES[i]] ?? 0;
      for (const x of t.rounds[1]) if (x.done && x.seats.includes(i)) points += x.points[x.seats.indexOf(i)];
      return { player: i, points, won: 0, lost: 0, drawn: 0 };
    }).sort((a, b) => b.points - a.points);
    const cards = { Robin: "Lathril, Blade of the Elves", Theo: "Talrand, Sky Summoner", Priya: "Krenko, Mob Boss", Wen: "Sythis, Harvest's Hand" };
    t.people.forEach((p, i) => { p.commanders = cards[NAMES[i]] ? [cards[NAMES[i]]] : []; });
    return t;
  }

  function ended(you) {
    if (params.get("n") === "32") {
      const t = state(everybody(32), you == null ? null : 3, [[], [], [], [], []], { stage: "over", time_left: undefined });
      t.standings = t.people.map((p, i) => ({ player: i, points: 15 - Math.floor(i / 2.5), won: 5 - Math.floor(i / 7), lost: Math.floor(i / 7), drawn: i % 6 === 5 ? 1 : 0 }));
      return t;
    }
    const names = everybody(13);
    const t = state(names, you, [[], [], [], []], { stage: "over", time_left: undefined });
    const lines = [["Juniper", 12, 4, 0], ["Priya", 9, 3, 1], ["Bartholomew Featherstone", 9, 3, 1], ["Robin", 9, 3, 1], ["Hal", 9, 3, 1], ["Mia", 7, 2, 1, 1], ["Theo", 6, 2, 2], ["Wen", 6, 2, 2], ["Ines", 6, 2, 2], ["Mara", 4, 1, 2, 1], ["Tobias", 3, 1, 3], ["Sam", 3, 1, 3], ["Noor", 0, 0, 4]];
    t.standings = lines.map(([name, points, won, lost, drawn = 0]) => ({ player: NAMES.indexOf(name), points, won, lost, drawn }));
    return t;
  }

  // ---- what is shown ---------------------------------------------------------------------------------------------------
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const when = async (ok) => { for (let i = 0; i < 200 && !ok(); i += 1) await sleep(50); };
  const M = () => window.Menus;
  const click = async (text) => {
    const find = () => [...document.querySelectorAll("#stage button")].find((b) => b.textContent.trim() === text);
    await when(find);
    find()?.click();
  };

  // a tournament's room, as the app would say it: the state first, then the room
  function rounds(t, yours) {
    // `&rounds=7&at=6`: so many rounds in all, and which of them is played
    if (params.has("rounds")) {
      t.total = +params.get("rounds");
      const now = t.rounds[t.rounds.length - 1], at = Math.min(t.total, +(params.get("at") ?? 2));
      t.rounds = t.stage === "over" ? Array(t.total).fill([]) : [...Array(at - 1).fill([]), now];
    }
    tour = t;
    const seats = t.people.map((p) => person(p.name, { ready: true }));
    const view = room(seats, t.you, { yours, kind: t.kind, format: t.format, games: t.games, tour: { rounds: 0, rounds_now: t.total, minutes: 50, started: true } });
    window.Tour.told(t);
    M().room.resume(view, view);
    window.__listen.tour({ payload: t });
  }

  (async () => {
    await when(() => window.Menus?.state.catalog && window.__listen?.tour);
    Object.assign(M().state.catalog.decks[0], { top: { name: "Lightning Bolt", cost: "{R}", types: "Instant", colors: "R" } });
    M().state.setup.you.deck = M().state.catalog.decks[0].id;
    const commanderRoom = params.has("commander");
    if (mode === "away" || mode === "turns") { await table(); return; }
    if (mode === "where" || mode === "add" || mode === "change" || mode === "join" || mode === "joinnew" || mode === "setup") {
      if (long) M().state.settings.name = "Abcdefghijklmnopqrstuvwx";
      M().room.open();
      await when(() => window.Servers.state.list.length === list.length && window.Servers.state.chosen === chosen);
      if (mode === "add") await click("Add server");
      if (mode === "change") await click("Change");
      if (mode === "setup") {
        await click("Tournament");
        Object.assign(window.Servers.state.tour, { plays: false, kind: commanderRoom ? "commander" : "duel" });
        M().host().draw();
      }
      if (mode === "join" || mode === "joinnew") {
        M().state.online.address = ADDRESS;
        M().host().draw();
      }
      if (params.get("err")) { M().state.online.error = params.get("err"); M().host().draw(); }
      return;
    }
    if (mode === "room" || mode === "guest") {
      const host = mode === "room";
      const seats = host
        ? [person("Robin", { ready: true }), person("Mara", { ready: true }), person("Theo"), seat("open")]
        : [person("Robin", { ready: true }), person("Theo", { ready: true }), seat("computer", { name: "Ada", ready: true, deck_ok: true, ai: "Simple" }), person("Guest")];
      if (params.has("away")) Object.assign(seats[1], { away: true, away_for: 372, removable: true, ready: false });
      const view = room(seats, host ? 0 : 3, { yours: host, kind: "commander", format: "Any", games: 1 });
      M().room.resume(view, view);
      return;
    }
    const n = +(params.get("n") ?? (mode === "people32" ? 32 : 13));
    if (mode === "people" || mode === "people32") { const v = lobby(n, null, true, commanderRoom); M().room.resume(v, v); return; }
    if (mode === "lobby" || mode === "hosting") { const v = lobby(n, 0, mode === "hosting", commanderRoom); M().room.resume(v, v); return; }
    const robin = stretched("Robin", 0);
    const thirty = params.get("n") === "32";
    if (thirty && ["host", "done", "timeover"].includes(mode)) {
      const host = mode === "host";
      rounds(thirtyTwo({ all: host, mine: mode === "done" ? [2, 1] : undefined, state: host ? { host: true, can_go_on: true } : mode === "timeover" ? { time_left: undefined, time_over: true } : {} }), host);
    } else if (thirty && (mode === "organiser" || mode === "alldone")) {
      const all = mode === "alldone";
      rounds(thirtyTwo({ all, nobody: true, state: { host: true, can_go_on: all } }), true);
    } else if (mode === "round") rounds(thirteen(robin), false);
    else if (mode === "timeover") rounds(thirteen(robin, { state: { time_left: undefined, time_over: true } }), false);
    else if (mode === "done") rounds(thirteen(robin, { mine: [2, 1] }), false);
    else if (mode === "bye") rounds(thirteen(robin, { bye: true }), false);
    else if (mode === "host") rounds(thirteen(robin, { all: true, state: { host: true, can_go_on: true } }), true);
    else if (mode === "commanderdone") {
      const t = commander();
      Object.assign(t.rounds[1][1], { done: true, points: [3, 2, 0, 1], id: undefined });
      Object.assign(t, { host: params.has("host"), can_go_on: params.has("host") });
      rounds(t, t.host);
    }
    else if (mode === "round32") rounds(thirtyTwo(), false);
    else if (mode === "commander") rounds(commander(), false);
    else if (mode === "organiser" || mode === "alldone") {
      const all = mode === "alldone";
      const t = thirteen(null, { all, state: { host: true, can_go_on: all, time_left: all ? 892 : 1930 } });
      if (!all) Object.assign(t.people[NAMES.indexOf("Ines")], { away: true, away_for: 372, removable: true });
      rounds(t, true);
    } else if (mode === "end") {
      const t = ended(params.has("organise") ? null : robin);
      t.host = params.has("organise");
      rounds(t, t.host);
    }
  })();

  // ---- at the table ----------------------------------------------------------------------------------------------------
  async function table() {
    const a = await fetch(`fixtures/${params.get("f") ?? "four-003-t7-priority"}.json`).then((r) => r.json());
    await sleep(300);
    const board = a.board;
    if (mode === "turns") {
      board.players.forEach((p) => { if (p.name === "Opponent") p.name = "Mia"; });
      const t = thirteen("Robin", { state: { time_left: undefined, time_over: true, more_turns: 5 } });
      tour = t;
      const view = room(t.people.map((p) => person(p.name)), 0, { tour: { rounds: 0, rounds_now: 4, minutes: 50, started: true } });
      window.Tour.told(t);
      M().room.resume(view, view);
      window.__listen.ask({ payload: { ...a, board } });
      window.Tour.wantTable = false;
      document.querySelector("#stage .billet")?.click();
      return;
    }
    const seconds = +(params.get("for") ?? 312);
    const seats = board.players.map((p) => person(p.name, { ready: true }));
    const away = Math.min(2, seats.length - 1);
    const gone = seats[away];
    Object.assign(gone, { away: true, away_for: seconds, removable: seconds >= 300 });
    const view = room(seats, board.me, { kind: seats.length > 2 ? "commander" : "duel", format: "Any", games: 1, phase: "playing" });
    M().room.resume(view, view);
    window.__listen.watch({ payload: { board, waiting: { id: away, name: board.players[away].name }, away: [away] } });
  }
})();
