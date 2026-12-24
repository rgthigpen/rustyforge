// What the app answers to draft and sealed, from dev/limited (written by `fixtures --limited` from the real code): a
// whole draft (the packs are those of a draft where every pick was the first card, whatever is taken here), a pool of
// ninety cards, and the rounds of tables of two, five and eight in each state. `?limited=start|mix|draft|build|rounds`
// goes there; `&pod=8|5|2` and `&r=1|1b|1c|2|2b|3|over` say which rounds. `?limited=cubes` is the Cubes tab and
// `?limited=cube` the editor of the first cube (a copy of the 360 card Pauper cube); `&cube=small|big|empty` opens another
// (40 cards, 534, none), and `&by=mv|type` lays it out so.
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

  // ---- the cube editor: three cubes as the app opened and checked them, and what is saved here
  const saved = new Map();
  const gone = new Set(); // cubes deleted on this page
  let known = null;
  async function cardsKnown() {
    if (known) return known;
    const all = await load("cubes"), map = new Map();
    for (const c of Object.values(all)) for (const x of c.view.main) map.set(x.name, x);
    const found = await fetch("decks/search.json").then((r) => r.json()).catch(() => ({}));
    for (const v of Object.values(found)) for (const x of v.cards ?? []) if (!map.has(x.name)) map.set(x.name, x);
    return (known = map);
  }
  // how many can sit down: a pack may be one card short (src/limited/products.rs, cube_players)
  const seatsFor = (cards, packs, size) => { for (let n = 8; n >= 2; n -= 1) if (Math.floor(cards / (n * packs)) + 1 >= size) return n; return 0; };
  const metaOf = (d, key, def) => Number(d.meta.find(([k]) => k === key)?.[1] ?? def);
  async function cubeView(d, cards) {
    const map = await cardsKnown();
    const n = d.main.reduce((t, l) => t + l.count, 0), size = metaOf(d, "Cards", 15), packs = metaOf(d, "Packs", 3);
    const v = { count: n, draft: seatsFor(n, packs, size), sealed: seatsFor(n, 6, size), unknown: [] };
    if (!cards) return v;
    const main = d.main.map((l) => ({ ...(map.get(l.name) ?? { name: l.name, img: `c|${l.name}|`, kind: "other", mv: 0, colors: "", playable: true, cost: null, types: "" }), count: l.count, own: l.set, art: l.art, bad: null, makes: "" }));
    return { ...v, main, side: [], commander: [], target: 40, shards: [], identity: null, slots: [], problem: null, bracket: null, readOnly: false };
  }
  async function cubeCommand(cmd, args) {
    const all = await load("cubes");
    if (cmd === "cube_open") {
      const pick = params.get("cube") ?? (args.id === null ? "empty" : args.id === "cube:own/Dads cube" ? "small" : args.id === "cube:own/Pauper night" ? "own" : args.id === "cube:Cube Tutor 360 Pauper" ? "pauper" : "big");
      const empty = { id: null, name: "New cube", kind: "duel", format: "Any", main: [], side: [], commander: [], meta: [["Packs", "3"], ["Cards", "15"]], extra: [], limited: true, cube: true };
      if (pick === "empty") return empty;
      const c = clone(all[pick === "pauper" ? "own" : pick]);
      if (pick === "pauper") c.draft.id = null;
      return c.draft;
    }
    if (cmd === "cube_save") {
      const d = args.draft, id = d.id ?? `cube:own/${d.name}`;
      saved.set(id, clone({ ...d, id }));
      return { id };
    }
    if (cmd === "cube_check") return cubeView(args.draft, args.cards);
    if (cmd === "cube_delete") {
      if (!args.id.startsWith("cube:own/")) throw "Only your own cubes can be deleted";
      gone.add(args.id);
      return null;
    }
    return undefined;
  }

  // a list of names or a CubeCobra export, read as the app reads it
  function readList(text) {
    const lines = text.split("\n").map((t) => t.replace(/\r$/, ""));
    const main = [];
    const shown = lines.map((t) => {
      if (!t.trim()) return { text: t, what: "blank", card: null, fix: null };
      const m = /^(\d+)x?\s+(.+)$/.exec(t.trim());
      const [count, name] = m ? [+m[1], m[2]] : [1, t.trim().replace(/^"|".*$/g, "")];
      if (/^(sideboard|maybeboard)/i.test(name)) return { text: t, what: "header", card: null, fix: null };
      if (/fake|nothing/i.test(name)) return { text: t, what: "unknown", card: null, fix: null };
      main.push({ name, count, set: null, art: null });
      return { text: t, what: "card", card: name, fix: null };
    });
    return { style: "mtgo", styleName: "MTGO list", name: null, lines: shown, main, side: [], commander: [] };
  }

  window.__limited = async (cmd, args) => {
    if (cmd.startsWith("cube_")) return cubeCommand(cmd, args);
    if (cmd === "deck_import" && args.cube) return readList(args.text);
    if (cmd === "deck_check" && args.draft.cube) return cubeView(args.draft, true);
    if (cmd === "limited_home") {
      const h = clone(await load("home"));
      h.products = h.products.filter((p) => !gone.has(p.id));
      // ?longcube: one cube with a very long name
      if (params.has("longcube")) { const c = h.products.find((p) => p.own); if (c) c.name = "Abcdefghij".repeat(6); }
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
    // the Cubes tab, and the editor of its first cube, or of a new one
    if (what === "cubes" || what === "cube") {
      setTimeout(() => {
        click("Cubes");
        if (what === "cube") {
          setTimeout(() => click(params.get("cube") === "empty" ? "+" : "Edit"), 300);
          const by = params.get("by");
          if (by) setTimeout(() => click(by === "mv" ? "Mana value" : "Type"), 1200);
        }
      }, 600);
      return;
    }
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
