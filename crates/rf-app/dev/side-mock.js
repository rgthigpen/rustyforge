// Sideboarding between the games of a match, for looking at the screens without the app. The end of a game:
// `?end=offline|room|event|pool` (`&nosb`: nothing to sideboard, `&done`: the match is over). The sideboard:
// `?side=1` as brought, `moved`, `short`, `online` (in a friends' room), `wait` (you are ready), `room` (the room's table,
// `&nosb`), and the hard cases `many` (15 cards, a deck of 80, four long names), `big` (25 in the sideboard), `one`,
// `empty`. `?side=pool` is the deck builder with the pool of dev/limited. Add `&look` to look at a card closely.
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const side = params.get("side"), end = params.get("end");
  if (!side && !end) return;
  const friends = ["online", "wait", "room"].includes(side) || end === "room" || end === "event";
  const pool = side === "pool" || end === "pool" || end === "event";
  const json = (path) => fetch(`${path}.json`).then((r) => r.json());
  const long = "Abcdefghijklmnopqrstuvwx";

  // the burn deck of the deck builder's fixtures, as brought and with some cards swapped
  async function burn() {
    const d = (await json("decks/check")).duel;
    // the fixture is four short of sixty
    d.main.find((c) => c.name === "Mountain").count += 4;
    const rows = [...d.main.map((c) => ({ ...c, firstMain: c.count, firstSide: 0 })), ...d.side.map((c) => ({ ...c, firstMain: 0, firstSide: c.count }))]
      .map((c) => ({ ...c, main: c.firstMain, side: c.firstSide }));
    const over = (list, from, n) => {
      const c = list.find((x) => (from === "side" ? x.side : x.main) > 0);
      if (!c) return;
      const k = Math.min(n, from === "side" ? c.side : c.main);
      c.main += from === "side" ? k : -k;
      c.side -= from === "side" ? k : -k;
    };
    if (["moved", "short", "online", "wait"].includes(side)) {
      const [first, second] = rows.filter((c) => c.firstSide), [a, b] = rows.filter((c) => c.firstMain && c.kind !== "land").slice(3);
      for (const c of [first, second]) over([c], "side", c.side);
      const n = first.firstSide + second.firstSide, k = Math.min(n, a.main);
      over([a], "main", k);
      over([b], "main", n - k);
      if (side === "short") over(rows.filter((c) => c.firstMain && c.main), "main", 1);
    }
    return { name: "Boros Burn", game: 2, names: ["You", "Ann"], wins: [0, 1], min: 60, most: 15, cards: rows };
  }

  // the hard cases, of the cards that the searches found
  async function many() {
    const found = Object.values(await json("decks/search")).flatMap((v) => v.cards);
    const all = [...new Map(found.map((c) => [c.name, c])).values()].filter((c) => c.kind !== "land");
    let at = 0;
    const next = (o) => ({ ...all[at % all.length], name: at < all.length ? all[at++].name : `${all[at % all.length].name} ${at++}`, ...o });
    const row = (main, sb, o) => next({ main, side: sb, firstMain: main, firstSide: sb, ...o });
    const cards = [];
    // mana values 0 to 6 and lands, twelve different cards at 2: 80 in all
    for (const [mv, kinds, each] of [[0, 2, 2], [1, 3, 4], [2, 12, 2], [3, 3, 4], [4, 2, 3], [5, 1, 3], [6, 2, 2]]) for (let i = 0; i < kinds; i += 1) cards.push(row(each, 0, { mv }));
    for (const [name, n] of [["Mountain", 6], ["Plains", 5], ["Sacred Foundry", 4]]) cards.push(row(n, 0, { name, kind: "land", mv: 0, img: `c|${name}|` }));
    for (let i = 0; i < 15; i += 1) cards.push(row(0, 1, {}));
    if (side === "big") for (const c of cards.filter((x) => x.firstMain).slice(2, 12)) { c.main -= 1; c.side += 1; }
    if (side === "one") cards.splice(cards.length - 14, 14);
    if (side === "empty") for (const c of cards.filter((x) => x.firstSide)) { c.main += c.side; c.side = 0; }
    const names = [long, long.toUpperCase(), `${long.slice(0, 20)}WWWW`, "MMMMMMMMMMMMMMMMMMMMMMMM"];
    return { name: "The Extremely Long Name of a Deck That Goes On and On and On and Never Quite Ends Anywhere", game: 3, names, wins: [1, 1, 0, 0], min: 60, most: 15, cards };
  }

  let data = null;
  const load = () => (data ??= ["many", "big", "one", "empty"].includes(side) ? many() : burn());

  const seat = (name, ready) => ({ name, who: "person", ready, deck_ok: true, away: false, ai: null });
  const view = {
    kind: "duel", format: "Any", games: 3, played: 1, wins: [0, 1], phase: "between", you: 0, sideboard: !params.has("nosb"),
    seats: [seat("Robin", side === "wait"), seat("Ann", side === "online")],
    ...(end === "event" ? { limited: { started: true } } : {}),
  };
  const tell = () => window.Menus.room.room(structuredClone(view));

  window.__sideboard = async (cmd, args) => {
    if (cmd === "sideboard") return structuredClone(await load());
    if (cmd === "sideboard_go") {
      const d = await load();
      d.cards.forEach((c, i) => { [c.main, c.side] = args.counts[i]; });
      if (friends) { view.seats[0].ready = true; setTimeout(tell); }
      return null;
    }
    if (cmd === "limited_sideboard") {
      const b = await json("limited/build");
      return { ...structuredClone(b.build), draft: structuredClone(b.suggested) };
    }
    if (cmd === "limited_sideboard_go") return null;
    if (cmd === "online_ready" && friends) { view.seats[0].ready = args.ready; setTimeout(tell); return null; }
    if (cmd === "leave") return null;
    if (cmd === "next_game") return new Promise(() => {});
    return undefined;
  };

  const when = async (ok) => { while (!ok()) await new Promise((r) => setTimeout(r, 50)); };
  (async () => {
    // and until the page has drawn its board, which would otherwise come in over what is set up here
    await when(() => window.Menus?.state.catalog && window.Menus.host()?.ui.board && window.__listen?.over);
    const M = window.Menus;
    const a = await json("fixtures/ask-23-won");
    if (friends) M.room.resume(structuredClone(view), { host: true, code: "K7MQ2XRD4B", table: "Robin" });
    if (side === "room") return;
    // the game is on the table
    M.host().back();
    const d = pool ? null : await load();
    const match = {
      over: params.has("done"), games: 3, names: d?.names ?? ["You", "Ann"], wins: d?.wins ?? [0, 1],
      sideboard: !params.has("nosb") && !params.has("done"), ...(pool ? { limited: "sealed-1" } : {}),
    };
    window.__listen.over({ payload: { text: "Ann wins on turn 9.", won: false, view: a.board, match } });
    if (!side) return;
    if (pool) window.Limited.sideboard(M.host(), "sealed-1");
    else window.Side.open(M.host());
    if (params.has("look")) {
      await when(() => document.querySelector(".sb-card"));
      document.querySelector(".sb-card").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
    }
  })();
})();
