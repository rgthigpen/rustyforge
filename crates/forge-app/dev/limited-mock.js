// What the app answers to draft and sealed, from dev/limited (written by `fixtures --limited` from the real code): a
// whole draft (the packs are those of a draft where every pick was the first card, whatever is taken here), a pool of
// ninety cards, and the rounds of tables of two, five and eight in each state. `?limited=start|mix|draft|build|rounds`
// goes there; `&pod=8|5|2` and `&r=1|1b|1c|2|2b|3|over` say which rounds.
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const memo = {};
  const load = (n) => (memo[n] ??= fetch(`limited/${n}.json`).then((r) => r.json()));
  const clone = (v) => structuredClone(v);
  const state = { picks: [], at: 0, pod: +(params.get("pod") ?? 8), rkey: params.get("r") ?? "2", deck: null, kind: "draft" };
  const ORDER = ["1", "1b", "1c", "2", "2b", "3", "over"];

  async function draftView(at) {
    const d = await load("draft");
    const p = d.packs[at];
    return {
      phase: "draft", id: "draft-1", name: d.name, kind: "draft", round: p.round, rounds: 3, pick: p.pick, of: p.of, total: p.total,
      pack: p.pack.map((n, i) => ({ ...d.cards[n], i })), picks: state.picks, seats: d.seats.slice(0, state.pod), pod: state.pod, direction: p.direction,
    };
  }

  const lineOf = (c) => ({ name: c.name, count: 1, set: c.set, art: `[${c.number}]` });

  // the cards a query leaves of a pool, as the search would (colors and words only)
  function find(cards, query) {
    let q = query.toLowerCase();
    const colors = /\bc[:=]([wubrgc]+)/.exec(q);
    q = q.replace(/\bc[:=][wubrgc]+/g, "");
    const words = q.split(/\s+/).filter(Boolean);
    return cards.filter((c) => {
      const has = (c.colors ?? "").toLowerCase();
      if (colors && (colors[1] === "c" ? has !== "" : ![...colors[1]].every((k) => has.includes(k)))) return false;
      return words.every((w) => c.name.toLowerCase().includes(w));
    });
  }

  window.__limited = async (cmd, args) => {
    if (cmd === "limited_home") {
      const h = clone(await load("home"));
      const n = params.get("events");
      if (n != null) h.events = h.events.slice(0, +n);
      return h;
    }
    if (cmd === "limited_start") {
      state.kind = args.draft ? "draft" : "sealed";
      state.pod = args.pod;
      state.picks = [];
      state.at = 0;
      if (args.draft) return draftView(0);
      return { phase: "build", id: "sealed-1", name: "Innistrad", kind: "sealed" };
    }
    if (cmd === "limited_open") {
      if (args.id.startsWith("draft")) return draftView(state.at);
      if (args.id.startsWith("sealed")) return { phase: "build", id: args.id, name: "Innistrad", kind: "sealed" };
      // an event of the start screen: a draft at a pick, a pool, or its rounds
      const home = await load("home");
      const e = home.events.find((x) => x.id === args.id);
      if (e?.phase === "draft") { state.picks = []; state.at = 19; return draftView(19); }
      return { phase: "build", id: args.id, name: e?.name ?? "Innistrad", kind: "sealed" };
    }
    if (cmd === "limited_pick") {
      const v = await draftView(state.at);
      state.picks = [...state.picks, v.pack[args.index]];
      state.at += 1;
      if (state.at >= 42) return { phase: "build", id: "draft-1", name: v.name, kind: "draft" };
      return draftView(state.at);
    }
    if (cmd === "limited_build") {
      const b = await load("build");
      const out = clone(b.build);
      state.deck = out.draft;
      return out;
    }
    if (cmd === "limited_suggest") return clone((await load("build")).suggested);
    if (cmd === "limited_deck") { state.deck = args.draft; return null; }
    if (cmd === "limited_ready") {
      state.rkey = "1";
      return { ...clone((await load("rounds"))[`${state.pod}-1`]), paused: false };
    }
    if (cmd === "limited_rounds") {
      const r = await load("rounds");
      return { ...clone(r[`${state.pod}-${state.rkey}`] ?? r["8-2"]), paused: params.has("paused") };
    }
    if (cmd === "limited_next") {
      const r = await load("rounds");
      const next = { 1: "2", "1b": "2", "1c": "2", 2: "3", "2b": "3" }[state.rkey];
      if (!next) throw "The other matches are still being played.";
      state.rkey = next;
      return clone(r[`${state.pod}-${next}`]);
    }
    if (cmd === "limited_play") throw "The page without the app starts no games.";
    if (cmd === "limited_keep") return "own:Kept.dck";
    if (cmd === "limited_delete") return null;
    // searching a pool
    if (cmd === "search_cards" && args.within) {
      const b = await load("build");
      const names = new Set(args.within);
      const all = find(Object.values(b.cards).filter((c) => names.has(c.name)), args.query).sort((x, y) => x.name.localeCompare(y.name));
      const pages = Math.max(1, Math.ceil(all.length / args.per)), page = args.page % pages;
      return { count: all.length, cards: all.slice(page * args.per, (page + 1) * args.per), bad: [], order: "name", page, pages, ms: 1 };
    }
    // the deck being built
    if (cmd === "deck_check" && args.draft.limited) {
      const b = await load("build");
      const lines = (list) => list.map((l) => ({ ...(b.cards[l.name] ?? { name: l.name, img: `c|${l.name}|`, kind: "other", mv: 0, playable: true }), count: l.count, own: l.set, art: l.art, bad: null, makes: [] }));
      const main = lines(args.draft.main);
      return { main, side: lines(args.draft.side), commander: [], count: main.reduce((n, c) => n + c.count, 0), target: 40, shards: [], identity: null, slots: [], problem: null, bracket: null, readOnly: false };
    }
    return undefined;
  };
  // a card looked at: the one fixture, with this card's face
  window.__limitedDetail = async (name, detail) => {
    const b = await load("build"), d = await load("draft");
    const c = b.cards[name] ?? d.cards[name];
    if (!c) return detail;
    return { ...detail, ...c, printings: detail.printings.map((p) => ({ ...p, img: c.img, set: c.set, number: c.number })), default: 0 };
  };

  // ?limited=...: go there
  window.__limitedGo = (what) => {
    const click = (text, i = 0) => [...document.querySelectorAll("#stage button")].filter((b) => b.textContent.trim().startsWith(text))[i]?.click();
    const wait = (f, ms) => new Promise((ok) => setTimeout(() => ok(f()), ms));
    window.Menus.limited();
    if (what === "start") return;
    if (what === "mix") { setTimeout(() => click("Mix"), 600); return; }
    (async () => {
      await wait(() => 0, 500);
      if (what === "draft") { click("Open"); return; }
      if (what === "build" || what === "rounds") {
        click("Sealed");
        await wait(() => click("Open"), 300);
        await wait(() => 0, 700);
        if (what === "rounds") {
          if (params.has("deck")) click("Build it for me");
          await wait(() => click("Build it for me"), 200);
          await wait(() => click("Ready"), 900);
        }
      }
    })();
  };
})();
