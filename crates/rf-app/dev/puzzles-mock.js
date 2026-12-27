// Puzzles as the app would answer them: made-up ones, over the board of fixtures/puzzle.json.
//
// `?puzzles` opens the list. `?f=puzzle&pz=start|goal|play|won|lost`: the panel before the puzzle is begun, the panel
// the goal opens, the puzzle on the table, solved, not solved. `&id=<id>` takes that puzzle, `&long` gives it a long text,
// `&goal=<words>` another goal. On the table a card that is cast solves the puzzle, and passing does not.
"use strict";
(() => {
  const params = new URLSearchParams(location.search);
  const COST = { "Lightning Bolt": ["{R}", "Instant", "R"], Shock: ["{R}", "Instant", "R"], "Giant Growth": ["{G}", "Instant", "G"], Fireball: ["{X}{R}", "Sorcery", "R"], "Serra Angel": ["{3}{W}{W}", "Creature - Angel", "W"], "Grizzly Bears": ["{1}{G}", "Creature - Bear", "G"], "Llanowar Elves": ["{G}", "Creature - Elf Druid", "G"], "Craw Wurm": ["{4}{G}{G}", "Creature - Wurm", "G"], Counterspell: ["{U}{U}", "Instant", "U"], Unsummon: ["{U}", "Instant", "U"], "Dark Ritual": ["{B}", "Instant", "B"], Terror: ["{1}{B}", "Instant", "B"], "Healing Salve": ["{W}", "Instant", "W"], Disenchant: ["{1}{W}", "Instant", "W"] };
  const card = (name) => { const [cost, types, colors] = COST[name]; return { name, cost, types, colors, img: `c|${name}|` }; };
  const TEXTS = [
    "Your opponent is at nine life and has two creatures. Everything you need is in front of you.",
    "The angel can block only one attacker.\nThe order of your spells matters.",
    "Your library is empty, so you will draw nothing more.",
    "Assume your opponent answers in the worst way for you. Cards they show you stay in their hand.",
  ];
  const LEVELS = ["easy", "medium", "hard", "very hard"];
  const HANDS = [["Lightning Bolt", "Giant Growth", "Shock", "Fireball"], ["Unsummon", "Counterspell"], ["Dark Ritual", "Terror", "Grizzly Bears", "Llanowar Elves", "Craw Wurm", "Shock", "Giant Growth"], ["Healing Salve", "Disenchant", "Serra Angel"], ["Giant Growth", "Grizzly Bears", "Giant Growth"]];
  const GOALS = ["Win this turn", "Win this turn", "Win in two turns", "Survive this turn", "Win before your opponent's next turn"];
  const group = (tab, code, name, n, titles) => ({ tab, code, name, puzzles: Array.from({ length: n }, (_, i) => {
    const k = code.charCodeAt(0) + i;
    return { id: `PS_${code}${i + 1}`, title: titles?.[i] ?? "", goal: titles && code === "TUT" ? "" : GOALS[(i + (code === "FDN" ? 0 : 1)) % GOALS.length], level: code === "TUT" ? "" : LEVELS[k % 4], text: TEXTS[k % TEXTS.length], hand: HANDS[k % HANDS.length].map(card), solved: false };
  }) });
  const all = [
    group("sets", "BLB", "Bloomburrow", 4), group("sets", "FDN", "Foundations", 15), group("sets", "DSK", "Duskmourn: House of Horror", 2),
    group("sets", "OTJ", "Outlaws of Thunder Junction", 3), group("sets", "MKM", "Murders at Karlov Manor", 1), group("sets", "LCI", "The Lost Caverns of Ixalan", 1),
    group("sets", "WOE", "Wilds of Eldraine", 1), group("sets", "MOM", "March of the Machine", 1), group("sets", "ONE", "Phyrexia: All Will Be One", 1), group("sets", "BRO", "The Brothers' War", 1),
    group("others", "OWN", "Odds and ends", 3, ["Three bears", "Out of the fire", "The last shock"]), group("others", "TUT", "Tutorial", 2, ["Casting a spell", "Attacking"]),
  ];
  all[0].puzzles[1].solved = true;
  all[10].puzzles.forEach((p) => { p.solved = true; });
  const LONG = Array.from({ length: 9 }, (_, i) => `${i + 1}. ${TEXTS[i % TEXTS.length].replace("\n", " ")}`).join("\n");

  const find = (id) => {
    for (const g of all) {
      const i = g.puzzles.findIndex((p) => p.id === id);
      if (i >= 0) return { g, i, p: g.puzzles[i] };
    }
    throw new Error(`no puzzle ${id}`);
  };
  // the puzzle that is played, as the app puts it into `ask` and `over`
  let now = null;
  const told = (id) => {
    const { g, i, p } = find(id);
    return { id, name: p.title || `${g.name} ${i + 1}`, goal: params.get("goal") ?? p.goal, level: p.level, text: params.has("long") ? LONG : p.text };
  };
  const puzzle = () => ({ ...told(now), solved: find(now).p.solved });
  const fixture = () => fetch("fixtures/puzzle.json").then((r) => r.json());
  const asked = async () => ({ ...(await fixture()), puzzle: puzzle() });
  const over = async (won) => {
    if (won) find(now).p.solved = true;
    return { text: won ? "Solved" : "Not solved", won, view: (await fixture()).board, puzzle: puzzle() };
  };
  const send = (name, payload) => setTimeout(() => window.__listen[name]({ payload }), 0);

  window.__puzzles = async (cmd, args) => {
    const mode = params.get("pz");
    if (cmd === "puzzles") return structuredClone(all);
    if (cmd === "start_puzzle") {
      now = args.id;
      send("ask", await asked());
      return { puzzle: told(now) };
    }
    if (cmd === "current") {
      if (params.has("puzzles") || mode === "start") return null;
      if (!mode) return undefined;
      now = params.get("id") ?? "PS_BLB1";
      if (mode !== "won" && mode !== "lost") return asked();
      const o = await over(mode === "won");
      return { over: o.text, won: o.won, board: o.view, puzzle: o.puzzle };
    }
    if (now === null) return undefined;
    if (cmd === "quit_match" || cmd === "start") { now = null; return cmd === "start" ? undefined : null; }
    if (cmd === "answer") {
      send("over", await over(args.picks[0] !== 0));
      return null;
    }
    return undefined;
  };

  // clicks the first of these that is there, once it is there
  const click = (find, tries = 100) => new Promise((done) => {
    const look = () => { const e = find(); if (e) { e.click(); done(); } else if ((tries -= 1) > 0) setTimeout(look, 50); };
    look();
  });
  const button = (selector, text) => () => [...document.querySelectorAll(selector)].find((b) => b.textContent.trim() === text);
  window.addEventListener("load", async () => {
    if (params.has("puzzles")) await click(button("button.item", "Puzzles"));
    if (params.get("pz") === "goal") await click(() => document.querySelector(".pz-ask"));
    if (params.get("pz") !== "start") return;
    await click(button("button.item", "Puzzles"));
    if (params.get("id")) {
      const { g, i } = find(params.get("id"));
      if (g.tab === "others") await click(button(".lm-tabs button", "Others"));
      await click(() => [...document.querySelectorAll(".lm-pack")].find((b) => b.textContent.startsWith(g.code)));
      await click(() => document.querySelector(`[aria-label^="Puzzle ${i + 1}"]`));
    }
    await click(() => document.querySelector(".lm .billet"));
  });
})();
