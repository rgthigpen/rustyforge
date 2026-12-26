// What the app answers to draft and sealed, from dev/limited (written by `fixtures --limited` from the real code): a
// whole draft (the packs are those of a draft where every pick was the first card, whatever is taken here), a pool of
// ninety cards, and the rounds of tables of two, five and eight in each state. `?limited=start|mix|draft|build|rounds`
// goes there; `&pod=8|5|2` and `&r=1|1b|1c|2|2b|3|over` say which rounds. `?limited=commander` is the Commander tab,
// `?limited=cubes` the Cubes tab and
// `?limited=cube` the editor of the first cube (a copy of the 360 card Pauper cube); `&cube=small|big|empty` opens another
// (40 cards, 534, none), and `&by=mv|type` lays it out so. A Commander draft (`limited/commander.json`, from the real code):
// `?limited=cdraft` is the draft at pick `&at=N` (default 30) with `&lead=none|one|two` chosen, `?limited=cbuild` the deck
// of its pool (`&outside=N` puts N cards outside the commanders' colors into it, `&nolead` has no commander), and
// `?limited=crounds` the tables, as `&pod` and `&r` say as above.
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const memo = {};
  const load = (n) => (memo[n] ??= fetch(`limited/${n}.json`).then((r) => r.json()));
  const clone = (v) => structuredClone(v);
  // a Commander draft: where it is, who leads, the deck
  const cd = { on: false, at: params.has("at") ? +params.get("at") : null, lead: null, picks: null, deck: null };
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

  // ---- a Commander draft ------------------------------------------------------------------------------------------
  const FC = () => load("commander");
  const LEADS = { none: [], one: 1, two: 2 };

  async function cdraftView(at) {
    const F = (await FC()).draft, p = F.packs[at];
    const names = cd.picks ?? F.states.picks.slice(0, at);
    const lead = cd.lead ?? [F.states.a, F.states.b].slice(0, LEADS[params.get("lead") ?? "none"] ?? 0);
    cd.lead = lead;
    const block = clone(F.states[lead.length > 1 ? "two" : lead.length ? "one" : "none"]);
    // what is outside the colors of the commander is known for the pack that the choice was made at
    if (at !== F.at) block.outside = [];
    return {
      phase: "draft", id: "cdraft-1", name: F.name, kind: "Draft", round: p.round, rounds: 3, pick: p.pick, of: p.of, total: p.total, twice: p.twice,
      pack: p.pack.map((n, i) => ({ ...F.cards[n], i })), picks: names.map((n, i) => ({ ...F.cards[n], i })), seats: F.seats.slice(0, state.pod), pod: state.pod,
      direction: p.direction, commander: block,
    };
  }

  // the crown is clicked: the commander, the partner (only the one that was found for it), or nobody
  function crowned(lead, name, F) {
    if (lead.includes(name)) return lead.filter((n) => n !== name);
    const pair = [F.states.a, F.states.b];
    if (lead.length === 1 && pair.includes(lead[0]) && pair.includes(name)) return [...lead, name];
    return [name];
  }

  const shortName = (n) => n.split(",")[0];
  async function cbuildData() {
    const B = (await FC()).build, out = clone(B.data);
    cd.on = true;
    out.id = "cdraft-1";
    const d = out.draft;
    if (params.has("nolead")) { d.side.push(...d.commander); d.commander = []; d.name = "Blue-Black deck"; }
    // `&outside=N`: cards that the commanders' colors do not hold, from the pool into the deck
    const more = +(params.get("outside") ?? 0);
    const wrong = new Set(B.outside);
    for (const l of d.side.filter((x) => wrong.has(x.name)).slice(0, more)) { l.count -= 1; d.main.push({ ...l, count: 1 }); }
    d.side = d.side.filter((l) => l.count > 0);
    cd.deck = d;
    return out;
  }

  async function ccheck(draft) {
    const B = (await FC()).build, cards = B.cards, one = (l) => ({ ...(cards[l.name] ?? { name: l.name, img: `c|${l.name}|`, kind: "other", mv: 0, playable: true }) });
    const lines = (list) => list.map((l) => ({ ...one(l), count: l.count, own: l.set, art: l.art, bad: null, makes: [] }));
    const main = lines(draft.main), led = draft.commander.map((l, i) => ({ ...one(l), i }));
    const free = B.free;
    const identity = led.length > 1 ? "UB" : led.length ? "B" : "";
    const count = main.reduce((n, c) => n + c.count, 0) + led.length;
    const wrong = led.length ? B.outside : [];
    return {
      main, side: lines(draft.side), commander: [], count, target: 60, shards: [], identity: null, slots: [], problem: null, bracket: null, readOnly: false,
      commanders: led,
      lead: {
        lead: led, free, leads: B.leads, identity, whole: led.length > 1, outside: wrong,
        problem: !led.length ? "has no commander" : count < 60 ? "has too few cards" : null,
      },
    };
  }

  function cmove(deck, name) {
    const B = deck, led = B.commander.find((l) => l.name === name);
    const give = (list, l) => { const t = list.find((x) => x.name === l.name); if (t) t.count += 1; else list.push({ ...l, count: 1 }); };
    const take = (list, nm) => { const l = list.find((x) => x.name === nm); if (!l) return null; const out = { ...l, count: 1 }; l.count -= 1; if (l.count <= 0) list.splice(list.indexOf(l), 1); return out; };
    const out = clone(deck);
    if (led) {
      out.commander = out.commander.filter((l) => l.name !== name);
      if (name !== "The Prismatic Piper") give(out.side, led);
    } else {
      const pair = out.commander.length === 1;
      if (!pair) for (const l of out.commander) if (l.name !== "The Prismatic Piper") give(out.side, l);
      if (!pair) out.commander = [];
      const got = take(out.side, name) ?? take(out.main, name) ?? { name, count: 1, set: "CMR", art: null };
      out.commander.push(got);
    }
    out.name = out.commander.length ? out.commander.map((l) => shortName(l.name)).join(" and ") : "Blue-Black deck";
    return out;
  }

  window.__limited = async (cmd_, args) => {
    const cmd0 = cmd_;
    // a Commander draft is asked for by its id
    if (args?.id?.startsWith("cdraft") || (cd.on && ["search_cards"].includes(cmd0) && args.within)) {
      const r = await commanding(cmd0, args);
      if (r !== undefined) return r;
    }
    return limitedCommand(cmd0, args);
  };

  async function commanding(c, args) {
    const F = await FC();
    if (c === "limited_open") { cd.on = true; cd.at ??= F.draft.at; return cdraftView(cd.at); }
    if (c === "limited_pick") {
      const v = await cdraftView(cd.at), taken = v.pack[args.index];
      cd.picks = [...v.picks.map((p) => p.name), taken.name];
      cd.at += 1;
      if (cd.at >= F.draft.packs.length) return { phase: "build", id: "cdraft-1", name: F.draft.name, kind: "Draft" };
      return cdraftView(cd.at);
    }
    if (c === "limited_lead" && args.deck) { const d = cmove(args.deck, args.name); cd.deck = d; return d; }
    if (c === "limited_lead") {
      cd.lead = crowned(cd.lead ?? [], args.name, F.draft);
      return cdraftView(cd.at);
    }
    if (c === "limited_build") return cbuildData();
    if (c === "limited_suggest") { const d = clone(F.build.suggested); d.commander = clone(F.build.data.draft.commander); cd.deck = d; return d; }
    if (c === "limited_deck") { cd.deck = args.draft; return null; }
    if (c === "limited_check") return ccheck(args.draft);
    if (c === "limited_ready") { state.rkey = "1"; return { ...clone(F.rounds[`${state.pod}-1`]), paused: false }; }
    if (c === "limited_rounds") return { ...clone(F.rounds[`${state.pod}-${state.rkey}`] ?? F.rounds["8-2"]), paused: params.has("paused") };
    if (c === "limited_next") {
      const next = { 1: "2", "1b": "2", "1c": "2", 2: "3", "2b": "3" }[state.rkey];
      if (!next) throw "The other tables are still being played.";
      state.rkey = next;
      return clone(F.rounds[`${state.pod}-${next}`]);
    }
    if (c === "limited_keep") return "own:Kept.dck";
    if (c === "search_cards") {
      const names = new Set(args.within);
      const all = find(Object.values(F.build.cards).filter((x) => names.has(x.name)), args.query).sort((x, y) => x.name.localeCompare(y.name));
      const pages = Math.max(1, Math.ceil(all.length / args.per)), page = args.page % pages;
      return { count: all.length, cards: all.slice(page * args.per, (page + 1) * args.per), bad: [], order: "name", page, pages, ms: 1 };
    }
    return undefined;
  }

  async function limitedCommand(cmd, args) {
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
      cd.on = false;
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
    const b = await load("build"), d = await load("draft"), f = cd.on || params.get("limited")?.startsWith("c") ? await FC() : null;
    const c = f?.build.cards[name] ?? f?.draft.cards[name] ?? b.cards[name] ?? d.cards[name];
    if (!c) return detail;
    return { ...detail, ...c, printings: detail.printings.map((p) => ({ ...p, img: c.img, set: c.set, number: c.number })), default: 0 };
  };

  // ?limited=...: go there
  window.__limitedGo = (what) => {
    const click = (text, i = 0) => [...document.querySelectorAll("#stage button")].filter((b) => b.textContent.trim().startsWith(text))[i]?.click();
    const wait = (f, ms) => new Promise((ok) => setTimeout(() => ok(f()), ms));
    window.Menus.limited();
    if (what === "start") return;
    // a Commander draft: its draft, its deck, or its tables
    if (what === "cdraft" || what === "cbuild" || what === "crounds") {
      setTimeout(async () => {
        cd.on = true;
        const id = "cdraft-1", name = (await FC()).draft.name;
        if (what === "cdraft") window.Limited.enter(await window.__limited("limited_open", { id }));
        else if (what === "cbuild") window.Limited.enter({ phase: "build", id, name, kind: "Draft" });
        else window.Limited.enter(await window.__limited("limited_rounds", { id }));
      }, 400);
      return;
    }
    if (what === "mix" || what === "commander") { setTimeout(() => click(what === "mix" ? "Mix" : "Commander"), 600); return; }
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
