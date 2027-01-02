// The window: what the game asks (src/seat.rs) and the answers, the menu, the log. The table is drawn by table.js.
"use strict";

(() => {
  const { invoke, convertFileSrc } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const { el, px, rich } = window.Table;
  const stage = document.getElementById("stage");

  const ui = {
    board: null,
    ask: null,
    zone: null,
    // public decklists: the last message said they are (`lists`), and the deck that is looked at, { seat, list }
    lists: false,
    deck: null,
    // what the last message said of Claude's seats (`claude`)
    claude: null,
    stopWin: null,
    picks: [],
    // combat: whom the creatures that are clicked attack; the blocks declared so far, as [blocker, attacker]; the
    // attacker whose pile is picked to be blocked; an open "how many", and the number of a question about one
    at: null,
    plan: [],
    sel: null,
    many: null,
    n: null,
    // what is typed to find a name or a type among many; the table looked at instead of the cards spread over it
    query: "",
    // how far the cards of a search are scrolled
    spreadTop: 0,
    peek: false,
    // why the last attack or blocks were not allowed, shown by the card until then
    noteUntil: 0,
    flash: 0,
    // the card whose ways to be played are shown next to it
    ways: null,
    // cards picked in the hand, being put in order in the window before they are sent: the question it shows
    ordering: null,
    // where each permanent was drawn last: the menu of a card that asks after it has left goes there
    lastAt: new Map(),
    // the card looked at closely, after a right click: { id, c } (its face as it was clicked)
    close: null,
    play: null,
    // the menu screen in front of the table (menus.js), or null for the table
    screen: "main",
    log: false,
    // the entries of the game's log that were read, how many there are, where the window was scrolled to and whether it
    // follows the newest, and how many there were when the last question was answered
    logs: [], logTotal: 0, logTop: 0, logFollow: true, logSeen: 0, logBusy: false, logAt: 0,
    over: null,
    won: false,
    // the match the game is in: games, played, wins, names, over
    match: null,
    // the puzzle that is played ({ id, name, goal, level, text }), and its panel while it is open: "start" before the
    // puzzle is begun, "goal" when the goal was clicked
    puzzle: null,
    pzPanel: null,
    status: "",
    // everyone's stops in this game, by seat, once the game has said them (src/stops.rs)
    stops: null,
    // online: the connection is `away` while it is cut and being restored; `gone` is why the room is over for this
    // person; the seats (of the game) whose people are away; a question over the table (`{ text, yes, no, go }`)
    link: null,
    gone: null,
    away: [],
    question: null,
    // how long somebody has been away, as this window saw it
    awayClock: window.Online.tracker(),
    // at a server's table the server says how long; else this window counts
    awayText: (pid) => awaySaid(pid)?.text ?? ui.awayClock.text(pid, Date.now()),
    canRemove: (pid) => !window.Menus.room.server() || !!awaySaid(pid)?.removable,
    // the host's window may take somebody who is away out of the game
    onRemove: null,
    picture: (key) => convertFileSrc(key, "card"),
    // the stops of a player as the table draws them: this game's, else the settings'
    stopsOf: (pid) => ui.stops?.[pid] ?? (pid === ui.board?.me ? settings().stops_yours : settings().stops_theirs),
    // a stud is clicked: the stop is set or cleared for that player, for this game
    onStop: (pid, step, on) => {
      invoke("set_stop", { player: pid, step, on }).then((all) => { ui.stops = all; draw(); }).catch(() => {});
    },
    openZone: (pid) => { ui.zone = pid; draw(); },
    closeZone: () => { ui.zone = null; draw(); },
    // the deck of a player is asked for each time, and shown when it is there
    openDeck: (pid) => {
      ui.deck = { seat: pid, list: null };
      invoke("decklist", { seat: pid }).then((chunk) => { if (chunk) gotList(chunk); }).catch(() => {});
    },
    closeDeck: () => { ui.deck = null; draw(); },
    // the window of an opponent's stops
    openStops: (pid) => { ui.stopWin = pid; draw(); },
    closeStops: () => { ui.stopWin = null; draw(); },
  };

  // the settings, as the menus keep them
  const settings = () => window.Menus.state.settings ?? {};

  // the pictures of the players are asked for the way card pictures are
  window.Avatar.picture(ui.picture);

  // what the settings say about how the table looks and moves; applied as soon as one is chosen
  function look() {
    const s = settings();
    document.body.dataset.sick = s.sick ?? "marked";
    document.body.style.setProperty("--move", { "at once": "0s", slow: ".7s" }[s.moves] ?? ".25s");
    window.Motion.use(s.moves);
    ui.scale = { small: 0.85, large: 1.15 }[s.card_size] ?? 1;
    ui.fill = s.shape === "fill";
    ui.eachAttack = s.attacks === "each";
    stage.classList.toggle("fill", ui.fill);
    if (!ui.screen) draw();
  }

  function fit() {
    const scale = Math.min(window.innerWidth / 1440, window.innerHeight / 900);
    // a skin drawn on a grid needs the table's corner on a whole device pixel
    const dpr = window.devicePixelRatio || 1, on = (n) => (window.Skin.lines.grid ? Math.round(n * dpr) / dpr : n);
    stage.style.transform = `translate(${on((window.innerWidth - 1440 * scale) / 2)}px, ${on((window.innerHeight - 900 * scale) / 2)}px) scale(${scale})`;
  }

  // the question is answered: nothing is asked until the game asks again
  function sent(command, args) {
    // nothing is answered while what a puzzle asks is open over the table
    if (ui.pzPanel) return;
    // the answer carries the number of the question it answers; the host drops any other
    args = { ...args, q: ui.ask?.q ?? 0 };
    ui.logSeen = ui.logs.length;
    ui.ask = null;
    ui.picks = [];
    ui.plan = [];
    ui.many = null;
    ui.ways = null;
    ui.ordering = null;
    ui.close = null;
    ui.zone = null;
    ui.deck = null;
    ui.peek = false;
    draw();
    invoke(command, args).catch((e) => { ui.status = String(e); draw(); });
  }

  const reply = (picks) => sent("answer", { picks });
  // what is being tried: do it, or take it back
  const confirm = () => sent("confirm");
  const cancel = () => sent("cancel");

  const NAMES = { Attack: ["Attack", "No attack"], Block: ["Block", "No blocks"], Enlist: ["Enlist", "Don't enlist"], Band: ["Band", "No band"] };
  const { YES, COLOR, PICKED_IN_ORDER } = window.Looks;
  // the molten button's word for doing what is tried
  const DO = { cast: "Cast", play: "Play", activate: "Use", special: "Do" };
  // what picking cards does, for the molten button; and doing none of it, for the underlined one
  const VERB = { Discard: "Discard", Sacrifice: "Sacrifice", Reveal: "Reveal", Bottom: "Bottom", Splice: "Splice", Find: "Take",
    KeepLegend: "Keep", UntapSome: "Untap", Convoke: "Tap", Improvise: "Tap", Delve: "Exile", OpeningHand: "Use", Draft: "Draft", CardName: "Make", Target: "Target", AttachTo: "Attach" };
  const NONE = { Gift: "No gift", Assist: "No help", Splice: "No splice", OpeningHand: "None", Find: "Find nothing", UntapSome: "None", PlayAs: "Leave it" };
  // the cards drawn on the table, where a choice of one can be clicked: permanents, my hand, the stack
  function drawnIds(board) {
    const ids = new Set();
    for (const p of board?.players ?? []) {
      for (const c of p.battlefield ?? []) ids.add(c.id);
      if (p.me) for (const c of p.hand_cards ?? []) ids.add(c.id);
    }
    for (const it of board?.stack ?? []) if (it.card?.id != null) ids.add(it.card.id);
    // the planes that are face up, and the planar die
    for (const c of board?.planes?.up ?? []) ids.add(c.id);
    for (const d of board?.planes?.dice ?? []) ids.add(d);
    return ids;
  }

  // what kind of answer a question wants (looks.js)
  const shape = (a) => window.Looks.shape(a, () => drawnIds(ui.board));

  // cards picked in an order go to the window first, if there are several of them; else they are the answer
  function sendPicks(a) {
    if (!PICKED_IN_ORDER.includes(a.asks) || ui.picks.length < 2) return reply(ui.picks.slice());
    ui.ordering = { ...a, choices: ui.picks.map((i) => a.choices.find((c) => c.i === i)) };
    draw();
  }

  // what the question lets be done by clicking the table, and how the table is lit for it
  function play() {
    const a = ui.ask;
    const out = { lit: new Map(), marks: new Map(), litPlayers: new Map(), tags: [], lifeTags: [], tips: new Map(), onCard: () => null, onPlayer: () => null, ghost: null };
    if (!a) return out;
    if (a.refused && Date.now() < ui.noteUntil) out.notes = [[a.refused.card, a.refused.text]];
    if (a.asks === "Attack") return attacking(a, out);
    if (a.asks === "Block" && a.blocks) return blocking(a, out);
    // while an attack is exerted, paid for or banded, it shows
    if (a.declared?.length) {
      out.board = structuredClone(ui.board);
      const byId = window.Table.cardsOf(out.board);
      for (const d of a.declared) if (byId.has(d.card)) byId.get(d.card).attacking = d.at;
    }
    // the card that asks is lit, wherever it is on the table
    if (a.source?.id != null && !a.priority && !a.trying) out.lit.set(a.source.id, "target");
    if (a.from != null) out.lit.set(a.from, "target");
    if (a.asks === "CombatDamage") {
      out.lit.set(a.to, "pay");
      out.arrows = [[a.from, a.to, "hot"]];
    }
    // the card whose menu is open stays lit while something is tried as well
    if (hasMenu(a) && askedCard(a) != null) out.lit.set(askedCard(a), "target");
    const t = a.trying;
    if (a.priority) {
      // a card can be played or used in each of these ways; mana sources are not lit, as there would be no end to it
      const byCard = new Map();
      for (const c of a.choices) {
        if (c.card == null || !["play", "cast", "activate", "special", "mana"].includes(c.kind)) continue;
        if (!byCard.has(c.card)) byCard.set(c.card, []);
        byCard.get(c.card).push(c);
        if (c.kind !== "mana") out.lit.set(c.card, "usable");
      }
      // the card whose ways are shown is picked up
      if (ui.ways != null) out.lit.set(ui.ways, "target");
      out.onCard = (id) => {
        const list = byCard.get(id);
        if (!list) return null;
        return () => {
          // the card that is tried, clicked again, is done
          if (t?.confirm && t.preview.card === id) return confirm();
          if (window.Mana.lines(list).length === 1) return reply([list[0].i]);
          ui.ways = ui.ways === id ? null : id;
          ui.zone = null;
          draw();
        };
      };
      if (t?.confirm) {
        const pv = t.preview;
        for (const id of [...pv.tapped, ...pv.used]) out.lit.set(id, "pay");
        for (const id of pv.tapped) out.marks.set(id, "T");
        // what is sacrificed, discarded or exiled to pay
        for (const id of pv.used) out.marks.set(id, "✕");
        for (const tr of pv.triggers) {
          out.lit.set(tr.card, "trigger");
          if (tr.n > 1) out.tags.push([tr.card, "×" + tr.n]);
          if (tr.texts) out.tips.set(tr.card, tr.texts);
        }
        if (pv.card != null) out.lit.set(pv.card, "target");
        for (const l of pv.life) out.lifeTags.push([l.player, l.by]);
        if (pv.item) out.ghost = { card: pv.item.card, targets: pv.item.targets };
        for (const aim of pv.item?.targets ?? []) if (aim.player != null) out.litPlayers.set(aim.player, "target");
      }
      return out;
    }
    // paying by hand: what makes mana is lit, and a click taps it
    if (a.asks === "PayMana") {
      const byCard = new Map();
      for (const c of a.choices) {
        if (c.card == null || c.kind !== "mana") continue;
        if (!byCard.has(c.card)) byCard.set(c.card, []);
        byCard.get(c.card).push(c);
      }
      for (const id of byCard.keys()) out.lit.set(id, "usable");
      if (ui.ways != null) out.lit.set(ui.ways, "target");
      if (a.source?.id != null) out.lit.set(a.source.id, "target");
      // one way to make mana taps it; with several, the person picks, as Java's `InputPayMana.onCardSelected` asks
      out.onCard = (id) => {
        const list = byCard.get(id);
        if (!list) return null;
        return () => {
          if (window.Mana.lines(list).length === 1) return reply([list[0].i]);
          ui.ways = ui.ways === id ? null : id;
          ui.zone = null;
          draw();
        };
      };
      // one's own life total pays two life for a Phyrexian symbol, if that is offered. Java: `onPlayerSelected`
      const life = a.choices.find((c) => c.kind === "life");
      if (life) {
        const me = a.board?.me ?? ui.board?.me;
        out.litPlayers.set(me, "usable");
        out.playerTips = new Map([[me, "Pay 2 life"]]);
        out.onPlayer = (pid) => (pid === me ? () => reply([life.i]) : null);
      }
      return out;
    }
    // yes or no, asked by a card that lies nowhere on the table (in a graveyard, say): it is shown as if on the stack
    if (!t && shape(a) === "yesno" && a.source?.name && !a.board?.resolving && !drawnIds(ui.board).has(a.source.id)) out.ghost = { card: a.source, targets: [] };
    // a spell that an effect casts chooses its targets too, with no way back
    if (!t && a.asks === "Target" && a.source?.name) out.ghost = { card: a.source, targets: [] };
    if (t) {
      out.ghost = { card: t.card, targets: t.aims };
      for (const aim of t.aims) {
        if (aim.player != null) out.litPlayers.set(aim.player, "target");
        if (aim.card != null) out.lit.set(aim.card, "target");
      }
    }
    // the cards and players a question offers can be clicked on the table, unless they are spread out over it
    if (shape(a) !== "table") return out;
    const byCard = new Map(), byPlayer = new Map(), byItem = new Map();
    for (const c of a.choices) {
      if (c.item != null) byItem.set(c.item, c);
      else if (c.card != null && c.kind === "card") byCard.set(c.card, c);
      else if (c.card != null) out.lit.set(c.card, "pay");
      if (c.player != null) byPlayer.set(c.player, c);
    }
    const pick = (c) => {
      if (a.max === 1 && !PICKED_IN_ORDER.includes(a.asks)) return reply([c.i]);
      const k = ui.picks.indexOf(c.i);
      if (k >= 0) ui.picks.splice(k, 1);
      else if (a.max === 1) ui.picks = [c.i];
      else if (ui.picks.length < a.max) ui.picks.push(c.i);
      draw();
    };
    const look = (c) => (ui.picks.includes(c.i) ? "target" : "usable");
    for (const [id, c] of byCard) out.lit.set(id, look(c));
    for (const [pid, c] of byPlayer) out.litPlayers.set(pid, look(c));
    out.litItems = new Map([...byItem].map(([i, c]) => [i, look(c)]));
    // the order they are picked in, where it matters
    if (PICKED_IN_ORDER.includes(a.asks)) ui.picks.forEach((i, k) => { const c = a.choices[i]; if (c.card != null) out.marks.set(c.card, String(k + 1)); });
    out.onCard = (id) => (byCard.has(id) ? () => pick(byCard.get(id)) : null);
    out.onPlayer = (pid) => (byPlayer.has(pid) ? () => pick(byPlayer.get(pid)) : null);
    out.onItem = (i) => (byItem.has(i) ? () => pick(byItem.get(i)) : null);
    return out;
  }

  // ---- combat ---------------------------------------------------------------------------------------------------

  const targetKey = (t) => (t.player != null ? "p" + t.player : "c" + t.card);
  const power = (c) => Math.max(0, (c.now ?? c.pt ?? [0])[0] ?? 0);

  // identical permanents of one player are one pile: the cards of each, as the table will pile them
  function groupsOf(cards, byId) {
    const out = new Map();
    for (const c of cards) {
      const k = window.Table.pileKey(c, byId);
      if (!out.has(k)) out.set(k, []);
      out.get(k).push(c);
    }
    return [...out.values()];
  }

  function nameOf(board, t) {
    if (t.player != null) return board.players[t.player]?.name ?? "them";
    return t.name ?? "it";
  }

  // "how many" for a pile: the stepper in the panel, and what is done with the number
  function askMany(text, most, n, go) {
    ui.many = { text, most, n, go };
    draw();
  }

  // ATTACKING: whom first (a player, planeswalker or battle), then the creatures, which attack that one; clicked
  // again they stay home, or go at another one that is picked now. One that is the only one to attack needs no picking.
  function attacking(a, out) {
    const board = structuredClone(ui.board);
    out.board = board;
    const byId = window.Table.cardsOf(board);
    const targets = new Map();
    const options = new Map();
    for (const c of a.choices) {
      if (!c.at) continue;
      const k = targetKey(c.at);
      targets.set(k, c.at);
      if (!options.has(c.card)) options.set(c.card, new Map());
      options.get(c.card).set(k, c);
    }
    if (!targets.has(ui.at)) ui.at = targets.size === 1 ? [...targets.keys()][0] : null;
    const picked = new Map(ui.picks.map((i) => [a.choices[i].card, a.choices[i]]));
    for (const [id, c] of picked) if (byId.has(id)) byId.get(id).attacking = c.at;
    const flash = Date.now() < ui.flash;
    for (const [k, at] of targets) {
      const look = ui.at === k || flash ? "target" : targets.size > 1 ? "usable" : null;
      if (!look) continue;
      if (at.player != null) out.litPlayers.set(at.player, look);
      else out.lit.set(at.card, look);
    }
    const pickTarget = (k) => {
      // with only one there is nothing to pick
      if (targets.size > 1) ui.at = ui.at === k ? null : k;
      ui.many = null;
      draw();
    };
    const me = board.players.find((p) => p.id === board.me);
    const mine = me.battlefield.filter((c) => options.has(c.id));
    const piles = new Map();
    for (const g of groupsOf(mine, byId)) for (const c of g) piles.set(c.id, g);
    for (const g of new Set(piles.values())) {
      const home = !g[0].attacking;
      if (home && ui.at && g.some((c) => options.get(c.id).has(ui.at))) for (const c of g) out.lit.set(c.id, ui.many?.pile === g[0].id ? "target" : "usable");
    }
    const send = (cards) => {
      for (const c of cards) {
        const choice = options.get(c.id).get(ui.at);
        ui.picks = ui.picks.filter((i) => a.choices[i].card !== c.id);
        if (choice) ui.picks.push(choice.i);
      }
    };
    const home = (cards) => { ui.picks = ui.picks.filter((i) => !cards.some((c) => c.id === a.choices[i].card)); };
    const clickPile = (g) => {
      ui.many = null;
      if (g[0].attacking) {
        // home again, or over to whom is picked now
        if (!ui.at || targetKey(g[0].attacking) === ui.at) home(g);
        else send(g.filter((c) => options.get(c.id).has(ui.at)));
        return draw();
      }
      if (!ui.at) {
        ui.flash = Date.now() + 900;
        setTimeout(draw, 950);
        return draw();
      }
      const can = g.filter((c) => options.get(c.id).has(ui.at));
      if (!can.length) return;
      if (can.length === 1) { send(can); return draw(); }
      ui.many = { text: `How many attack ${nameOf(board, targets.get(ui.at))}?`, most: can.length, n: can.length, pile: g[0].id, go: (n) => { send(can.slice(0, n)); ui.many = null; draw(); } };
      draw();
    };
    out.onCard = (id) => {
      for (const [k, at] of targets) if (at.card === id) return () => pickTarget(k);
      const g = piles.get(id);
      return g ? () => clickPile(g) : null;
    };
    out.onPlayer = (pid) => (targets.has("p" + pid) ? () => pickTarget("p" + pid) : null);
    // the damage coming at each, if nothing is blocked
    const coming = new Map();
    for (const c of me.battlefield) if (c.attacking) {
      const k = targetKey(c.attacking);
      coming.set(k, (coming.get(k) ?? 0) + power(c));
    }
    for (const [k, n] of coming) {
      if (!n) continue;
      const t = targets.get(k);
      if (t?.player != null) out.lifeTags.push([t.player, -n]);
      else if (t) out.tags.push([t.card, "−" + n, "loss"]);
    }
    return out;
  }

  // BLOCKING: an attacker (or its pile) first, then the creatures that block it. One of the pile is taken out for
  // each, and the rest stays; a pile of blockers, or one that blocks several, asks how many. Clicked again, a blocker
  // blocks nothing.
  function blocking(a, out) {
    const board = structuredClone(ui.board);
    out.board = board;
    const byId = window.Table.cardsOf(board);
    const opts = new Map(a.blocks.map((o) => [o.blocker, o]));
    const plan = ui.plan.filter(([b, at]) => opts.get(b)?.attackers.includes(at));
    ui.plan = plan;
    for (const [b, at] of plan) {
      const bc = byId.get(b), ac = byId.get(at);
      if (bc) bc.blocking = [...(bc.blocking ?? []), at];
      if (ac) ac.blocked_by = [...(ac.blocked_by ?? []), b];
    }
    const attackers = new Set(a.blocks.flatMap((o) => o.attackers));
    const theirs = board.players.flatMap((p) => p.battlefield.filter((c) => attackers.has(c.id)));
    const aPiles = new Map();
    for (const g of groupsOf(theirs, byId)) for (const c of g) aPiles.set(c.id, g);
    if (ui.sel != null && !aPiles.has(ui.sel)) ui.sel = null;
    const sel = ui.sel != null ? aPiles.get(ui.sel) : null;
    const me = board.players.find((p) => p.id === board.me);
    const mine = me.battlefield.filter((c) => opts.has(c.id));
    const bPiles = new Map();
    for (const g of groupsOf(mine, byId)) for (const c of g) bPiles.set(c.id, g);
    const count = (b) => plan.filter(([x]) => x === b).length;
    for (const g of new Set(aPiles.values())) for (const c of g) out.lit.set(c.id, g === sel ? "target" : "usable");
    if (sel) {
      for (const g of new Set(bPiles.values())) {
        const free = g.filter((c) => !count(c.id) || count(c.id) < opts.get(c.id).most);
        if (free.some((c) => sel.some((x) => opts.get(c.id).attackers.includes(x.id) && !plan.some(([b, at]) => b === c.id && at === x.id)))) {
          for (const c of g) if (!count(c.id)) out.lit.set(c.id, ui.many?.pile === g[0].id ? "target" : "usable");
        }
      }
    }
    const keepPicked = (S, used) => {
      // the pile stays picked: the next blocker takes another of it
      const left = S.filter((x) => !used.includes(x.id));
      ui.sel = left.length ? left[0].id : used[0] ?? null;
    };
    const add = (pairs, S) => {
      ui.plan = [...ui.plan, ...pairs];
      ui.many = null;
      keepPicked(S, pairs.map(([, at]) => at));
      draw();
    };
    const clickBlocker = (g) => {
      ui.many = null;
      const first = g[0];
      const o = opts.get(first.id);
      const busy = g.filter((c) => count(c.id));
      const S = sel ?? [];
      const open = (b) => S.filter((x) => o.attackers.includes(x.id) && !plan.some(([y, at]) => y === b && at === x.id));
      if (busy.length) {
        const onSel = busy.some((c) => plan.some(([b, at]) => b === c.id && S.some((x) => x.id === at)));
        if (!S.length || onSel || count(first.id) >= o.most || !open(first.id).length) {
          ui.plan = ui.plan.filter(([b]) => !g.some((c) => c.id === b));
          return draw();
        }
        // one that blocks several takes on another
        const room = Math.min(o.most - count(first.id), open(first.id).length);
        if (room === 1 || S.length === 1) return add([[first.id, open(first.id)[0].id]], S);
        return askMany(`How many does it block?`, room, 1, (n) => add(open(first.id).slice(0, n).map((x) => [first.id, x.id]), S));
      }
      if (!S.length) return;
      const free = open(first.id);
      if (!free.length) return;
      if (S.length === 1) return add([[first.id, free[0].id]], S);
      if (g.length > 1) {
        // each of a pile of blockers blocks one of the pile of attackers
        const most = Math.min(g.length, free.length);
        ui.many = { text: "How many block?", most, n: 1, pile: first.id, go: (n) => add(g.slice(0, n).map((c, i) => [c.id, free[i].id]), S) };
        return draw();
      }
      const room = Math.min(o.most, free.length);
      if (room === 1) return add([[first.id, free[0].id]], S);
      ui.many = { text: "How many does it block?", most: room, n: 1, pile: first.id, go: (n) => add(free.slice(0, n).map((x) => [first.id, x.id]), S) };
      draw();
    };
    out.onCard = (id) => {
      if (aPiles.has(id)) return () => { ui.many = null; ui.sel = sel?.some((c) => c.id === id) ? null : id; draw(); };
      const g = bPiles.get(id);
      return g ? () => clickBlocker(g) : null;
    };
    // what reaches you unless it is blocked
    let coming = 0;
    for (const c of theirs) if (c.attacking?.player === board.me && !(c.blocked_by ?? []).length) coming += power(c);
    if (coming) out.lifeTags.push([board.me, -coming]);
    return out;
  }

  // the stepper for a number: fewer, the number, more, and all of them. A number of mana is a mana symbol.
  function stepper(panel, text, least, most, n, set, all, mana) {
    const words = el("div", "words");
    words.append(questionLine(text));
    const box = el("div", "many");
    if (mana === "X") box.append(window.Table.pip("X", 58));
    const fewer = el("button", "step-button", null, "−");
    fewer.onclick = () => set(Math.max(least, n - 1));
    const more = el("button", "step-button", null, "+");
    more.onclick = () => set(Math.min(most, n + 1));
    let middle;
    if (mana === "generic") {
      middle = el("div", "many-pip");
      middle.append(window.Table.pip(String(n), 88));
    } else {
      middle = el("input", "many-n");
      middle.value = String(n);
      middle.setAttribute("aria-label", text);
      middle.onchange = () => { const v = parseInt(middle.value, 10); set(Number.isNaN(v) ? n : Math.max(least, Math.min(most, v))); };
    }
    box.append(fewer, middle, more);
    if (all) {
      const every = el("button", "second every", null, all);
      every.onclick = () => set(most);
      box.append(every);
    }
    panel.append(words, box);
  }

  // the molten button, for what is done most
  function act(text, onclick, enabled = true) {
    // a mana symbol takes the room of one letter or so
    const seen = text.replace(/\{[^}]*\}/g, "●");
    const small = seen.length > 7;
    // a skin with a wide face has a smaller one, so that the button stays beside a hand of any size
    const size = small ? 44 : window.Skin.lines.act ?? 60;
    const f = window.Skin.fit(seen, size);
    const b = el("button", "act" + (small ? " small" : ""), { width: px(f.w), height: px(f.h), lineHeight: px(f.h), ...(!small && { fontSize: px(size) }) });
    b.insertAdjacentHTML("beforeend", window.Skin.billet(f.w, f.h));
    const words = el("span");
    words.append(text === seen ? text : rich(text, small ? 22 : 30));
    b.append(words);
    b.disabled = !enabled;
    b.onclick = onclick;
    return b;
  }

  // the underlined one under it
  function second(text, onclick) {
    const b = el("button", "second", null, text);
    b.onclick = onclick;
    return b;
  }

  // the cards a choice is about light up while the pointer is on the choice
  function hover(e, card) {
    if (card == null) return;
    const find = () => stage.querySelectorAll(`.card[data-id="${card}"]`);
    e.onmouseenter = () => find().forEach((c) => c.classList.add("look-target"));
    e.onmouseleave = () => find().forEach((c) => c.classList.remove("look-target"));
  }

  // what is asked, in a line or two, with mana as its symbols
  function questionLine(text) {
    const s = String(text ?? "").replace(/:( \(|$)/, "$1");
    const line = el("div", "question");
    line.append(rich(s.length > 120 ? s.slice(0, 118).trimEnd() + "…" : s, 20));
    if (s.length > 120) line.title = s;
    return line;
  }

  // a choice picked, or taken back; one only replaces another
  function togglePick(a, c) {
    const k = ui.picks.indexOf(c.i);
    if (k >= 0) ui.picks.splice(k, 1);
    else if (a.max === 1) ui.picks = [c.i];
    else if (ui.picks.length < a.max) ui.picks.push(c.i);
    draw();
  }

  const picksOk = (a) => ui.picks.length >= a.min && ui.picks.length <= a.max;

  // ---- cards spread over the table ------------------------------------------------------------------------------

  const LEAN = [-1.4, 0.8, 1.9, -0.6, 1.2, -2, 0.4];
  const SPREAD = ["spread", "scry", "lines", "search", "names", "piles"];

  // a card by its name only, as a card that is named, drafted or made is
  const named = (name) => ({ name, img: `c|${name}|` });

  // a choice as a card to draw: its face from the question, else the permanent or the spell as the board has it
  function faceOf(c) {
    if (c.face) return c.face;
    if (c.card == null) return null;
    for (const p of ui.board?.players ?? []) {
      const f = p.battlefield.find((x) => x.id === c.card) ?? (p.me ? p.hand_cards.find((x) => x.id === c.card) : null);
      if (f) return f;
    }
    return (ui.board?.stack ?? []).find((it) => it.card?.id === c.card)?.card ?? null;
  }

  // where n cards lie in rows between `left` and `right` from `top`: as big as they can be while they fit in `high`,
  // the rows as even as they can be, with `words` of room under each; past what fits they go on, and the spread scrolls
  function lay(n, top, left = 64, right = 1130, most = 168, high = 700, words = 30) {
    const count = Math.max(n, 1);
    const fit = (size) => {
      const gap = Math.round(size * 0.16);
      const most = Math.max(1, Math.floor((right - left + gap) / (size + gap)));
      const rows = Math.ceil(count / most);
      return { size, gap, rows, per: Math.ceil(count / rows), rowH: size * 1.4 + gap + words };
    };
    const sizes = [168, 150, 132, 116, 104, 92, 80].filter((s) => s <= most);
    const L = sizes.map(fit).find((f) => f.rows * f.rowH <= high) ?? fit(sizes[sizes.length - 1]);
    const across = Math.min(count, L.per);
    const x0 = left + (right - left - (across * (L.size + L.gap) - L.gap)) / 2;
    return { size: L.size, rowH: L.rowH, rows: L.rows, at: (i) => [x0 + (i % L.per) * (L.size + L.gap), top + Math.floor(i / L.per) * L.rowH] };
  }

  // one choice in the spread: a card, lifted and lit when picked, with what it does under it; a player by name
  function item(c, x, y, size, ctx, o = {}) {
    const face = c.player != null ? null : o.face ?? faceOf(c);
    let e;
    if (face) {
      e = window.Table.card({ ...face, tapped: false }, size, { x, y: y - (o.picked ? 22 : 0), turn: LEAN[c.i % LEAN.length], z: 10 + c.i, look: o.picked ? "target" : o.look, upright: true }, ctx);
    } else {
      const who = ui.board.players[c.player];
      e = el("button", "spread-name", { left: px(x), top: px(y + size * 0.45), width: px(size) }, who ? (who.me ? "You" : who.name) : c.text);
      if (o.picked) e.classList.add("on");
      ctx.layer.append(e);
    }
    if (o.onclick) {
      e.classList.add("can");
      e.onclick = (ev) => { ev.stopPropagation(); o.onclick(); };
    }
    if (c.what) ctx.layer.append(el("div", "under", { left: px(x - 8), top: px(y + size * 1.4 + 4), width: px(size + 16), fontSize: px(size < 120 ? 14 : 16) }, c.what));
    return e;
  }

  // what the spread is, and where its cards are when they are all in one place: "Your library", "Ada's graveyard"
  function spreadTitle(a) {
    const zones = new Set(a.choices.map((c) => (c.zone && c.zone !== "Battlefield" ? c.zone + ":" + c.owner : "")));
    let where = "";
    if (zones.size === 1 && [...zones][0]) {
      const [zone, owner] = [...zones][0].split(":");
      const p = ui.board.players[Number(owner)];
      where = `${p?.me ? "Your" : (p?.name ?? "Their") + "'s"} ${zone.toLowerCase()}`;
    }
    // scry and surveil say only that: the two places say the rest
    const from = a.source?.name ? ` (${a.source.name})` : "";
    const HOW_MANY = ["", "one", "two", "three", "four", "five"];
    if (shape(a) === "piles") return { text: "Choose a pile" + from, where };
    if (a.asks === "Mode") return { text: (a.min === a.max ? `Choose ${HOW_MANY[a.max] ?? a.max}` : `Choose up to ${HOW_MANY[a.max] ?? a.max}`) + from, where };
    const text = a.asks === "ScryBottom" ? "Scry" + from : a.asks === "Surveil" ? "Surveil" + from : a.question.replace(/:( \(|$)/, "$1");
    return { text, where };
  }

  // PICKING: any number of the cards, which are lifted; the molten button takes them
  function pickCards(a, inner, ctx) {
    if (window.Looks.searches(a)) return searchCards(a, inner, ctx);
    const L = lay(a.choices.length, 150);
    a.choices.forEach((c, k) => {
      const [x, y] = L.at(k);
      item(c, x, y, L.size, ctx, { picked: ui.picks.includes(c.i), onclick: () => togglePick(a, c) });
    });
    inner.style.minHeight = px(Math.max(900, 150 + L.rows * L.rowH + 40));
  }

  // SEARCHING a library: its cards by name; many of them have a box to type in, and scroll under it
  function searchCards(a, inner, ctx) {
    const many = a.choices.length > 12;
    const layer = el("div", many ? "search-cards" : "spread-layer");
    inner.append(layer);
    const top = many ? 30 : 150;
    const fill = () => {
      layer.replaceChildren();
      const list = window.Looks.shown(a.choices, ui.query, ui.picks);
      const L = lay(list.length, top, 64, 1130, 168, many ? 610 : 700, 0);
      list.forEach((c, k) => {
        const [x, y] = L.at(k);
        item(c, x, y, L.size, { ...ctx, layer }, { picked: ui.picks.includes(c.i), onclick: () => togglePick(a, c) });
      });
      // room under the last row
      if (many) layer.append(el("div", null, { position: "absolute", left: "0px", top: px(top + L.rows * L.rowH), width: "1px", height: "1px" }));
    };
    if (many) {
      const box = el("div", "pick-find", { left: "66px", top: "136px" });
      box.insertAdjacentHTML("beforeend", window.Skin.glass(34));
      inner.append(box);
      const input = finder(box, () => { ui.spreadTop = 0; fill(); });
      // Enter picks the first card that fits, and takes it once it is picked
      input.onkeydown = (e) => {
        if (e.key !== "Enter" || e.repeat) return;
        const first = ui.query.trim() ? window.Looks.found(window.Looks.byName(a.choices), ui.query)[0] : null;
        if (first && !ui.picks.includes(first.i)) togglePick(a, first);
        else if (ui.picks.length && picksOk(a)) sendPicks(a);
      };
      // where it was scrolled to stays when a card is picked
      layer.onscroll = () => { ui.spreadTop = layer.scrollTop; };
      requestAnimationFrame(() => { layer.scrollTop = ui.spreadTop; });
    }
    fill();
  }

  // SCRY and SURVEIL: two places, the top of the library and the bottom or the graveyard; a card clicked goes over
  function twoPlaces(a, inner, ctx) {
    const away = a.away === "graveyard" ? "Graveyard" : "Bottom";
    const top = a.choices.filter((c) => !ui.picks.includes(c.i));
    const gone = a.choices.filter((c) => ui.picks.includes(c.i));
    const place = (label, list, y) => {
      inner.append(el("div", "panel-title place", { left: "64px", top: px(y) }, label));
      const L = lay(list.length, y + 54, 64, 1130, 160, 300);
      list.forEach((c, k) => {
        const [x, yy] = L.at(k);
        item(c, x, yy, L.size, ctx, { onclick: () => togglePick(a, c) });
      });
    };
    place("On top", top, 150);
    place(away, gone, 520);
  }

  // what is typed, to find among many: the box, which keeps what was typed and where the cursor is
  function finder(inner, onInput) {
    const input = el("input", "find");
    input.value = ui.query;
    input.setAttribute("aria-label", "Find");
    input.spellcheck = false;
    input.oninput = () => { ui.query = input.value; onInput(); };
    inner.append(input);
    requestAnimationFrame(() => { input.focus(); input.setSelectionRange(input.value.length, input.value.length); });
    return input;
  }

  // the choices that fit what is typed
  const found = (list, text) => window.Looks.found(list, ui.query, text);

  // MODES and other words: the card that asks, big, and the choices as lines struck beside it; a long list is searched
  function lineUp(a, inner, ctx, s) {
    const src = a.source && (a.source.name || a.source.hidden) ? a.source : null;
    let x = 90;
    if (src) {
      window.Table.card({ ...src, tapped: false }, 250, { x: 90, y: 160, turn: -1.5, z: 5, upright: true }, ctx);
      x = 400;
    }
    const box = el("div", "lines" + (s === "search" ? " many-lines" : ""), { left: px(x), top: s === "search" ? "230px" : "170px", width: px(1130 - x) });
    const fill = () => {
      box.replaceChildren();
      const list = s === "search" ? found(a.choices, (c) => c.text).slice(0, 36) : a.choices;
      for (const c of list) {
        const b = el("button", "line" + (ui.picks.includes(c.i) ? " on" : ""));
        b.append(rich(c.way ?? c.text, 24));
        b.onclick = () => (a.max === 1 ? reply([c.i]) : togglePick(a, c));
        box.append(b);
      }
      box.dataset.n = String(list.length);
    };
    if (s === "search") {
      const input = finder(inner, fill);
      Object.assign(input.style, { left: px(x), top: "150px" });
      input.onkeydown = (e) => {
        if (e.key !== "Enter") return;
        const first = found(a.choices, (c) => c.text)[0];
        if (first && ui.query.trim()) reply([first.i]);
      };
    }
    fill();
    inner.append(box);
  }

  // NAMES: cards by name, to draft, make or name; many of them are searched
  function nameCards(a, inner, ctx) {
    const many = a.choices.length > 12;
    const layer = el("div", "spread-layer");
    inner.append(layer);
    const sub = { ...ctx, layer };
    const fill = () => {
      layer.replaceChildren();
      const list = many ? found(a.choices, (c) => c.text).slice(0, 24) : a.choices;
      if (many && !ui.query.trim()) return;
      const L = lay(list.length, many ? 240 : 160, 64, 1130, 150, many ? 620 : 700);
      list.forEach((c, k) => {
        const [x, y] = L.at(k);
        item(c, x, y, L.size, sub, { face: named(c.text), picked: ui.picks.includes(c.i), onclick: () => togglePick(a, c) });
      });
    };
    if (many) {
      const input = finder(inner, fill);
      Object.assign(input.style, { left: "64px", top: "150px" });
      input.onkeydown = (e) => {
        if (e.key !== "Enter") return;
        const list = found(a.choices, (c) => c.text);
        if (list.length && ui.query.trim()) { ui.picks = [list[0].i]; draw(); }
      };
    }
    fill();
  }

  // PILES: two piles, each a fan of its cards; the one clicked is taken
  function twoPiles(a, inner, ctx) {
    a.choices.forEach((c, k) => {
      const x0 = k === 0 ? 70 : 610;
      const picked = ui.picks.includes(c.i);
      const names = c.pile ?? [];
      const head = el("div", "panel-title place", { left: px(x0), top: "130px" });
      head.append(document.createTextNode(names.length === 1 ? "1 card" : `${names.length} cards`));
      inner.append(head);
      const step = names.length > 1 ? Math.min(110, 330 / (names.length - 1)) : 0;
      names.forEach((name, j) => {
        const img = c.pile_img?.[j];
        const e = window.Table.card(name ? { ...named(name), ...(img && { img }) } : { hidden: true }, 160, { x: x0 + j * step, y: 200 - (picked ? 22 : 0), turn: LEAN[(j + k) % LEAN.length], z: 10 + j, look: picked ? "target" : undefined, upright: true }, ctx);
        e.classList.add("can");
        e.onclick = () => togglePick(a, c);
      });
      if (!names.length) {
        const nothing = el("button", "spread-name", { left: px(x0), top: "290px", width: "220px" }, "Nothing");
        nothing.onclick = () => togglePick(a, c);
        if (picked) nothing.classList.add("on");
        inner.append(nothing);
      }
    });
  }

  // the cards of a question spread over the darkened table; the table can be looked at for a moment
  function spreadView() {
    const a = ui.ask;
    const s = shape(a);
    const ordering = s === "stack" || ui.ordering;
    if (!ordering && !SPREAD.includes(s)) return null;
    if (ui.peek) {
      const back = el("button", "second peek", { zIndex: 1300 }, "Back to the choice");
      back.onclick = () => { ui.peek = false; draw(); };
      return back;
    }
    const look = () => { ui.peek = true; draw(); };
    if (ordering) {
      const back = ui.ordering ? () => { ui.ordering = null; draw(); } : null;
      return window.Order.view({ ask: ui.ordering ?? a, board: ui.board, picture: ui.picture, faceOf, reply, redraw: draw, back, peek: look });
    }
    const veil = el("div", "overlay veil spread", { zIndex: 1300 });
    const inner = el("div", "inner");
    veil.append(inner);
    const ctx = { layer: inner, at: new Map(), lit: new Map(), marks: new Map(), tips: new Map(), picture: ui.picture, onCard: null };
    const { text, where } = spreadTitle(a);
    const title = el("div", "panel-title spread-title");
    title.append(rich(text.length > 90 ? text.slice(0, 88) + "…" : text, 30));
    inner.append(title);
    if (where) inner.append(el("div", "spread-where", null, where));
    const peek = el("button", "second spread-peek", null, "Table");
    peek.onclick = look;
    inner.append(peek);
    if (s === "spread") pickCards(a, inner, ctx);
    else if (s === "scry") twoPlaces(a, inner, ctx);
    else if (s === "names") nameCards(a, inner, ctx);
    else if (s === "piles") twoPiles(a, inner, ctx);
    else lineUp(a, inner, ctx, s);
    return veil;
  }

  // ---- the panel: the molten button, the underlined one, and words only for what has nothing to click ----------

  function askPanel() {
    const a = ui.ask;
    const panel = el("div", null, { zIndex: 1500 });
    panel.id = "ask";
    if (!a) {
      // the game is over: the next game of the match, or back to the menu
      if (ui.over && ui.puzzle) {
        // a puzzle: the next one, or the same again; or back to the list
        const go = ui.won ? act("Next", nextPuzzle) : act("Restart", restartPuzzle);
        panel.append(go, second("Puzzles", () => { openMenu(); }));
      } else if (ui.over && window.Menus.room.tour()) {
        // the next game of the match, on this table; or the match is over: back to the rounds
        if (ui.match && !ui.match.over) panel.append(act("Next game", nextOnline), sideboardWord() ?? second("Menu", () => { openMenu(); }));
        else panel.append(act("Continue", () => { clearTable(); toTour(); }), second("Menu", () => { openMenu(); }));
      } else if (ui.over && window.Menus.room.event()) {
        const id = ui.match?.limited;
        // the next game of the match, on this table; or the match is over: back to the rounds
        if (ui.match && !ui.match.over) panel.append(act("Next game", nextOnline), sideboardWord() ?? second("Menu", () => { openMenu(); }));
        else panel.append(act("Continue", () => { clearTable(); openRounds(id); }), second("Menu", () => { openMenu(); }));
      } else if (ui.over && window.Menus.room.in()) {
        // the friends are still there: the next game, or another match
        const go = (ready) => { clearTable(); window.Menus.room.show(ready); };
        if (ui.match && !ui.match.over) {
          panel.append(act("Next game", () => go(true)));
          const swap = sideboardWord();
          if (swap) panel.append(swap);
        }
        else panel.append(act("Play again", () => go(false)), second("Leave", () => { clearTable(); window.Menus.room.leave(); }));
      } else if (ui.over && ui.match && !ui.match.over) {
        panel.append(act("Next game", nextGame), sideboardWord() ?? second("Menu", () => { openMenu(); }));
      } else if (ui.over && ui.match?.limited) {
        // the match of a draft or sealed event is over: back to its rounds
        const id = ui.match.limited;
        panel.append(act("Continue", () => { invoke("quit_match"); openRounds(id); }), second("Menu", () => { invoke("quit_match"); openMenu(); }));
      } else if (ui.over) panel.append(act("Menu", () => { invoke("quit_match"); openMenu(); }));
      return panel;
    }
    // how many of a pile: the number, then send them or not
    if (ui.many) {
      const m = ui.many;
      stepper(panel, m.text, 1, m.most, m.n, (v) => { m.n = v; draw(); }, m.most > 2 ? `All ${m.most}` : null);
      panel.append(act(`${a.asks === "Block" ? "Block" : "Send"} ${m.n}`, () => m.go(m.n)), second("Cancel", () => { ui.many = null; draw(); }));
      return panel;
    }
    const s = shape(a);
    const t = a.trying;
    // the window of an order has its own button
    if (s === "stack" || ui.ordering) {
      if (t) panel.append(second("Not yet", cancel));
      return panel;
    }
    const cs = a.choices;
    const words = el("div", "words");
    if (a.refusal) words.append(el("div", "refusal", null, a.refusal));
    // while something is tried, it can be taken back: underlined if that place is free, else as a word
    const back = (free) => { if (t) (free ? panel.append(second("Not yet", cancel)) : words.append(wordChoice("Not yet", cancel))); };
    const done = () => { panel.prepend(words); return panel; };
    switch (s) {
      case "attack":
        panel.append(act("Attack", () => ui.picks.length && reply(ui.picks.slice()), ui.picks.length > 0), second("No attack", () => reply([])));
        return panel;
      case "block":
        panel.append(act("Block", () => ui.plan.length && sent("block", { pairs: ui.plan.slice() }), ui.plan.length > 0), second("No blocks", () => sent("block", { pairs: [] })));
        return panel;
      // something to know before the game goes on, such as a search that found nothing
      case "notice":
        words.append(questionLine(a.notice));
        panel.append(act("OK", () => reply([0])));
        return done();
      case "pay": {
        // what is still owed; the rest is clicked on the table, or left to Auto
        const owed = el("div", "question");
        owed.append(rich(a.cost ?? "", 26));
        words.append(owed);
        const auto = cs.find((c) => c.text === "Auto"), cancel = cs.find((c) => c.text === "Cancel");
        panel.append(act("Auto", () => reply([auto.i])), second("Cancel", () => reply([cancel.i])));
        return done();
      }
      case "mulligan":
        // Yes is to take a mulligan
        panel.append(act("Keep", () => reply([1])), second("Mulligan", () => reply([0])));
        return done();
      case "yesno": {
        const [yes, no] = YES[a.asks](a);
        words.append(questionLine(a.question));
        panel.append(act(yes, () => reply([0])), second(no, () => reply([1])));
        back(false);
        return done();
      }
      case "number":
        numberPanel(a, panel);
        back(true);
        return panel;
      // the lines are next to the card that asks (waysOf): here what is asked, and the way out where there is one
      case "mana":
        back(true);
        return done();
      case "menu":
        words.append(questionLine(a.question));
        // two things are what they are: neither is left out
        if (a.min === 0 && a.wanted !== "Either") panel.append(second(t ? "Not yet" : NONE[a.asks] ?? "None", t ? cancel : () => reply([])));
        else back(true);
        return done();
      case "colors": {
        words.append(questionLine(a.question));
        const box = el("div", "colors");
        for (const c of cs) {
          const b = el("button", "color" + (ui.picks.includes(c.i) ? " on" : ""));
          b.append(window.Table.pip(COLOR[c.text.toLowerCase()] ?? "C", 56));
          b.title = c.text;
          b.setAttribute("aria-label", c.text);
          b.onclick = () => togglePick(a, c);
          box.append(b);
        }
        words.append(box);
        panel.append(act("Done", () => picksOk(a) && reply(ui.picks.slice()), picksOk(a)));
        back(true);
        return done();
      }
      case "dice": {
        words.append(questionLine(a.question));
        const box = el("div", "dice");
        for (const c of cs) {
          // the planar die has faces and no numbers
          const b = el("button", "die" + (ui.picks.includes(c.i) ? " on" : ""), null, c.n == null ? "" : String(c.n));
          if (c.n == null) {
            b.insertAdjacentHTML("beforeend", window.Skin.die(c.text));
            b.setAttribute("aria-label", c.text);
          }
          b.setAttribute("aria-pressed", String(ui.picks.includes(c.i)));
          b.onclick = () => togglePick(a, c);
          box.append(b);
        }
        words.append(box);
        const d = window.Looks.dice(a, ui.picks);
        panel.append(act(d.label, () => d.ready && reply(ui.picks.slice()), d.ready), second(d.none, () => reply([])));
        return done();
      }
      case "scry":
        panel.append(act("Done", () => reply(ui.picks.slice())));
        back(true);
        return panel;
      case "spread": case "names": case "piles": {
        const k = ui.picks.length;
        const verb = s === "piles" ? "Take" : a.verb ?? VERB[a.asks] ?? (a.wanted === "Name" ? "Name it" : "Choose");
        const label = a.max > 1 && k ? `${verb} ${k}` : verb;
        panel.append(act(label, () => picksOk(a) && k > 0 && sendPicks(a), picksOk(a) && k > 0));
        if (a.min === 0) panel.append(second(t ? "Not yet" : NONE[a.asks] ?? "None", t ? cancel : () => reply([])));
        else back(true);
        return panel;
      }
      case "lines": case "search":
        if (a.max > 1) {
          const k = ui.picks.length;
          panel.append(act(k ? `Done ${k}` : "Done", () => picksOk(a) && reply(ui.picks.slice()), picksOk(a)));
        }
        if (a.min === 0) panel.append(second(t ? "Not yet" : NONE[a.asks] ?? "None", t ? cancel : () => reply([])));
        else back(true);
        return panel;
      default:
        break;
    }
    if (!cs.length) return panel;
    const choice = (c, onclick) => {
      const b = el("button", "choice");
      b.append(rich(c.text, 20));
      b.onclick = onclick;
      hover(b, c.card);
      return b;
    };
    // the table is how to act: a choice that is a card or a player drawn there gets no word of its own, nor does one in
    // a pile there, which is lit for it and opens
    const piled = new Set([...stage.querySelectorAll(".zone-top")].flatMap((e) => e.pile));
    const ACTS = ["play", "cast", "activate", "special", "mana"];
    const clickable = (c) =>
      c.player != null || c.item != null ||
      // the planar die is a button of its own, drawn next to the plane (the dice of the others are not offered words)
      (c.card != null && ACTS.includes(c.kind) && !!ui.board?.planes?.dice?.includes(c.card)) ||
      (a.priority && ACTS.includes(c.kind) && piled.has(c.card)) ||
      (c.card != null && (a.priority ? ACTS.includes(c.kind) : c.kind === "card") && !!stage.querySelector(`.card[data-id="${c.card}"]`));
    if (t?.confirm) {
      // what it is, and do it or not: what it taps and triggers is marked on the table
      const said = (t.preview.text ?? "").replace(/\{[^}]*\}/g, "").trim();
      if (said && said.length <= 34) words.append(el("div", "question", null, said));
      const way = cs.find((c) => c.i === t.choice)?.way;
      const word = t.preview.kind === "special" && way && way.length <= 9 ? way : DO[t.preview.kind] ?? "Do it";
      panel.append(act(word, confirm), second("Not yet", cancel));
    } else if (a.priority) {
      const pass = cs.find((c) => c.kind === "pass");
      const rest = cs.filter((c) => c.kind !== "pass" && !c.same && !clickable(c));
      // what makes mana for later comes last
      rest.sort((x, y) => (x.kind === "mana") - (y.kind === "mana"));
      for (const c of rest) words.append(choice(c, () => reply([c.i])));
      const stacked = ui.board?.stack?.length > 0;
      if (pass) panel.append(act(stacked ? "Resolve" : "Pass", () => reply([pass.i])));
      // all of a stack at once: over the molten button, where a single thing on it needs no more than that
      if (pass && ui.board?.stack?.length > 1) {
        const all = second("Resolve stack", () => sent("resolve_stack"));
        all.classList.add("all-stack");
        panel.append(all);
      }
      const mine = ui.board?.active === ui.board?.me;
      panel.append(second(mine ? "Pass the turn" : "Pass until my turn", () => sent("pass_turn")));
    } else {
      words.append(questionLine(a.question));
      const [doIt, none] = NAMES[a.asks] ?? [VERB[a.asks] ?? "Done", NONE[a.asks] ?? "None"];
      const worded = cs.filter((c) => !clickable(c));
      if (a.max === 1 && !PICKED_IN_ORDER.includes(a.asks)) {
        for (const c of worded) words.append(choice(c, () => reply([c.i])));
        if (a.min === 0 && t) words.append(choice({ text: none }, () => reply([])));
        if (t) panel.append(second("Not yet", cancel));
        else if (a.min === 0) panel.append(second(none, () => reply([])));
      } else {
        // several, in the order they are picked: on the table or here
        for (const c of worded) {
          const b = choice(c, () => togglePick(a, c));
          if (ui.picks.includes(c.i)) b.classList.add("on");
          words.append(b);
        }
        const k = ui.picks.length;
        panel.append(act(a.max > 1 && k ? `${doIt} ${k}` : doIt, () => picksOk(a) && sendPicks(a), picksOk(a)));
        if (t) panel.append(second("Not yet", cancel));
        else if (a.min === 0) panel.append(second(none, () => reply([])));
      }
    }
    return done();
  }

  // between two games of a match, where this player may sideboard: a draft or sealed deck in the deck builder, any
  // other on the screen of side.js
  function sideboardWord() {
    if (!ui.match?.sideboard) return null;
    return second("Sideboard", () => {
      ui.status = "";
      const id = ui.match.limited;
      if (window.Menus.room.event() || id) window.Limited.sideboard(host, id);
      else window.Side.open(host);
    });
  }

  // a word to click in the panel, for what has nothing to click on the table
  function wordChoice(text, onclick) {
    const b = el("button", "choice", null, text);
    b.onclick = onclick;
    return b;
  }

  // a number: the stepper, from the usual one, to what may be chosen only. X, more mana and help are mana.
  function numberPanel(a, panel) {
    const numbers = a.choices.map((c) => c.n);
    const least = Math.min(...numbers), most = Math.max(...numbers);
    // X and how many to draw start from the most, which is what is wanted most often; the rest from the first
    const start = ["X", "DrawUpTo"].includes(a.asks) ? most : numbers[0];
    if (ui.n == null || !numbers.includes(ui.n)) ui.n = start;
    const mana = a.asks === "X" ? "X" : ["MoreMana", "Help"].includes(a.asks) ? "generic" : null;
    stepper(panel, a.question, least, most, ui.n, (v) => {
      // only what may be chosen
      const up = v > ui.n;
      let k = v;
      while (!numbers.includes(k) && k >= least && k <= most) k += up ? 1 : -1;
      if (numbers.includes(k)) ui.n = k;
      draw();
    }, null, mana);
    const n = ui.n;
    const LABEL = { X: `X ${n}`, MoreMana: `+${n}`, Times: `${n}×`, Help: `Pay ${n}`, DrawUpTo: `Draw ${n}`, CombatDamage: `Deal ${n}` };
    panel.append(act(LABEL[a.asks] ?? String(n), () => reply([a.choices.find((c) => c.n === ui.n).i])));
  }


  // ---- a card looked at closely ---------------------------------------------------------------------------------

  // what the question lets be done with a card right now: its choices, mana last
  function actionsOf(id) {
    const a = ui.ask;
    if (!a?.priority || a.trying) return [];
    return a.choices.filter((c) => c.card === id && ["play", "cast", "activate", "special", "mana"].includes(c.kind))
      .sort((x, y) => (x.kind === "mana") - (y.kind === "mana"));
  }

  function lookAt(c) {
    ui.close = { id: c.id, c: { ...c, tapped: false }, on: ui.screen ? window.Menus.state.screen : null };
    draw();
  }

  // the Oracle texts that were asked for, by the picture of the card: null while one is on its way or if there is none
  const oracle = new Map();
  const pictureOf = (c) => (c.name ? c.img || `c|${c.name}|` : null);
  function oracleOf(c) {
    const key = pictureOf(c);
    if (!key) return null;
    if (!oracle.has(key)) {
      oracle.set(key, null);
      invoke("card_text", { img: key }).then((text) => {
        oracle.set(key, text ?? null);
        if (text && ui.close && pictureOf(closeCard()) === key) draw();
      }).catch(() => oracle.delete(key));
    }
    return oracle.get(key);
  }
  const closeCard = () => faceOf({ card: ui.close.id }) ?? ui.close.c;

  // a right click on any card whose face can be seen, wherever it is drawn, looks at it closely
  stage.addEventListener("contextmenu", (e) => {
    if (ui.screen) return lookOnScreen(e);
    e.preventDefault();
    const c = e.target.closest?.(".card")?.card;
    // a face-down permanent too: its back, with what everybody knows of it
    if (c?.name || (c?.hidden && c.face_down)) lookAt(c);
  });

  // the same on the screens of the menus, for a card that has no closer look of its own there (the deck builder's has).
  // What can be clicked may lie over the card that it shows
  function lookOnScreen(e) {
    if (e.defaultPrevented || e.target.closest?.(".dk-over, .closeup")) return;
    const on = e.target.closest?.(".card") ?? (e.target.closest?.(".deck-spot") && document.elementsFromPoint(e.clientX, e.clientY).map((x) => x.closest(".card")).find(Boolean));
    if (!on?.card?.name) return;
    e.preventDefault();
    lookAt(on.card);
  }

  // ---- dragging a card to the battlefield plays it, as a click on it does ------------------------------------------

  // where the hand begins, from the top of the table
  const HAND_LINE = 640;
  let drag = null, swallow = false;
  // the card that was dropped, until what it does is confirmed for it
  let dropped = null;

  stage.addEventListener("pointerdown", (e) => {
    if (ui.screen || e.button !== 0) return;
    const el = e.target.closest?.(".card");
    const c = el?.card;
    if (c?.id == null || el.closest(".closeup")) return;
    const first = actionsOf(c.id).find((x) => x.kind !== "mana");
    if (first) drag = { el, choice: first, x: e.clientX, y: e.clientY, ghost: null, from: el.closest("[data-win], .overlay") };
  });

  window.addEventListener("pointermove", (e) => {
    if (!drag) return;
    if (!drag.ghost) {
      // a click moves a little at most
      if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 8) return;
      const r = drag.el.getBoundingClientRect();
      drag.ghost = drag.el.cloneNode(true);
      drag.ghost.classList.add("dragged");
      Object.assign(drag.ghost.style, { width: r.width + "px", height: r.height + "px", transform: "none", left: "0", top: "0" });
      document.body.append(drag.ghost);
      drag.el.style.opacity = "0.35";
    }
    const g = drag.ghost;
    g.style.left = e.clientX - g.offsetWidth / 2 + "px";
    g.style.top = e.clientY - g.offsetHeight / 2 + "px";
  });

  window.addEventListener("pointerup", (e) => {
    const d = drag;
    drag = null;
    if (!d?.ghost) return;
    d.ghost.remove();
    d.el.style.opacity = "";
    // the click that ends a drag is not one
    swallow = true;
    setTimeout(() => { swallow = false; }, 0);
    const s = stage.getBoundingClientRect();
    const y = ((e.clientY - s.top) / s.height) * 900;
    const r = d.from?.getBoundingClientRect();
    const outside = !r || e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    if (y < HAND_LINE && outside) {
      dropped = d.choice.card;
      reply([d.choice.i]);
    }
  });

  window.addEventListener("click", (e) => {
    if (swallow) { e.stopPropagation(); e.preventDefault(); }
  }, true);

  // the card big in the middle, over the table, with what can be done with it
  function closeUp() {
    if (!ui.close) return [];
    const shut = () => { ui.close = null; draw(); };
    const box = el("div", "closeup", { zIndex: 6000 });
    box.onclick = shut;
    const size = 400;
    const ctx = { layer: box, at: new Map(), lit: new Map(), marks: new Map(), tips: new Map(), picture: ui.picture, onCard: null };
    const c = closeCard();
    const e = window.Table.card({ ...c, tapped: false, sick: false }, size, { x: 720 - size * (c.wide ? 0.7 : 0.5), y: 450 - size * (c.wide ? 0.5 : 0.7), upright: true, still: true, apart: true }, ctx);
    // its counters, beside it, where they hide none of its text
    const line = (k) => (k.kind === "P1P1" ? `+1/+1 ×${k.n}` : k.kind === "M1M1" ? `−1/−1 ×${k.n}` : `${k.kind.slice(0, 1)}${k.kind.slice(1).toLowerCase().replace(/_/g, " ")} ${k.n}`);
    const kept = (c.counters ?? []).filter((k) => k.n && k.kind !== "LOYALTY" && k.kind !== "DEFENSE");
    const side = el("div", "closeup-counters");
    // face down: that it is, and what everybody may know of it (a 2/2 creature, its ward). Its face is on show only
    // where the view sent it, to a player who may look at it
    if (c.face_down) {
      const what = [c.types, (c.now ?? c.pt)?.join("/")].filter(Boolean).join(" ");
      side.append(el("div", "counter-line", null, c.hidden ? `Face down${what ? `: ${what}` : ""}` : "Face down (you may look at it)"));
      if (c.hidden && (c.kws ?? []).length) side.append(el("div", "counter-line", null, c.kws.join(", ")));
    }
    // what the badges would say: power/toughness when it is not the printed one, loyalty, defense, damage
    const now = c.now ?? c.pt;
    const base = c.base ?? c.pt;
    if (now && base && (now[0] !== base[0] || now[1] !== base[1])) {
      const up = now[0] > base[0] || now[1] > base[1];
      side.append(el("div", "counter-line pt " + (up ? "up" : "down"), null, now.join("/")));
    }
    for (const [kind, word] of [["LOYALTY", "Loyalty"], ["DEFENSE", "Defense"]]) {
      const n = (c.counters ?? []).find((k) => k.kind === kind)?.n;
      if (n != null) side.append(el("div", "counter-line", null, `${word} ${n}`));
    }
    if (c.damage) side.append(el("div", "counter-line damage", null, `Damage ${c.damage}`));
    for (const k of kept) side.append(el("div", "counter-line", null, line(k)));
    // what is at work on it, and the abilities that something gave it
    for (const text of [...(c.work ?? []), ...(c.gained ?? [])]) { const p = el("div", "counter-line told"); p.append(rich(text, 20)); side.append(p); }
    if (side.children.length) box.append(side);
    // what it says by the Oracle, on the other side: the picture may be an old printing or in another language
    // (an effect without a picture of its own says it on its face)
    const text = c.effect ? c.img && c.says?.join("\n") : oracleOf(c);
    if (text) box.append(window.Table.rules("closeup-rules" + (c.wide ? " wide" : ""), null, text));
    delete e.dataset.id;
    e.removeAttribute("title");
    e.classList.add("big");
    e.onclick = (ev) => ev.stopPropagation();
    const list = actionsOf(ui.close.id);
    if (list.length) {
      const acts = el("div", "closeup-acts");
      // the molten button says what it does in one word; the others are their own text, with the mana symbols drawn
      const VERB = { play: "Play", cast: "Cast", activate: "Use", special: "Use", mana: "Tap" };
      const said = (x) => { const w = String(x.way ?? x.text); return w.length > 40 ? w.slice(0, 39).trimEnd() + "…" : w; };
      const underlined = (x) => { const b = el("button", "second"); b.append(rich(said(x), 20)); return b; };
      list.forEach((x, k) => {
        const b = k === 0 ? act(VERB[x.kind] ?? "Use", () => reply([x.i])) : underlined(x);
        b.title = x.text;
        b.onclick = (ev) => { ev.stopPropagation(); reply([x.i]); };
        acts.append(b);
      });
      box.append(acts);
    }
    return [box];
  }

  const fitClose = () => window.Table.fitRules(stage.querySelector(".closeup-rules"), 24);

  // the questions that are a menu next to a card, and the card: the one that asks, or whose mana abilities are offered
  const hasMenu = (a) => ["mana", "menu"].includes(shape(a));
  const askedCard = (a) => (shape(a) === "mana" ? a.choices[0]?.card ?? a.source?.id : a.source?.id);
  // how many lines the menu has that what is being resolved asks: it goes under that card, large in the corner, and
  // not beside the small one, which may be anywhere on the table
  const cornerLines = (a) => (hasMenu(a) && a.board?.resolving?.card?.id != null && askedCard(a) === a.board.resolving.card.id ? a.choices.length : 0);

  // the ways a card can be played or used, next to it; over the enlarged card that the mouse is on (#raised, 5000).
  // A question that is asked next to its card is this menu too, and cannot be closed
  function waysOf() {
    const a = ui.ask;
    const asked = hasMenu(a);
    let id, list;
    if (asked) {
      // not over what was opened to be looked at
      if (ui.zone != null || ui.deck || ui.close || ui.stopWin != null || ui.log) return [];
      id = askedCard(a);
      if (shape(a) === "menu") list = window.Looks.menuLines(a);
      else list = a.wanted === "Ability" ? window.Mana.lines(a.choices) : window.Mana.asked(a.choices);
    } else {
      if (ui.ways == null || !(a?.priority || a?.asks === "PayMana")) return [];
      id = ui.ways;
      list = window.Mana.lines(a.choices.filter((c) => c.card === id && (a.priority ? c.kind !== "pass" : c.kind === "mana")));
    }
    if (!list.length) return [];
    const box = el("div", "ways", { left: "0px", top: "0px", zIndex: 5100 });
    box.of = id;
    for (const c of list) {
      const b = el("button", "way can");
      b.append(rich(c.way, 22));
      b.title = c.title;
      b.onclick = (e) => {
        e.stopPropagation();
        // the kind goes with the ability, and the question which kind is then answered without being asked
        if (c.kind != null) sent("answer", { picks: [c.i], kind: c.kind });
        else reply([c.i]);
      };
      box.append(b);
    }
    // of two things, Enter takes the first
    if (asked && a.wanted === "Either") box.firstChild.classList.add("first");
    return [box];
  }

  // the middle of a card as it was drawn, and how wide and high it shows
  function cardRect(id, ctx) {
    const at = ctx.at.get(id);
    if (!at) return null;
    const e = stage.querySelector(`.card[data-id="${id}"]`);
    let w = e?.offsetWidth || 90, h = e?.offsetHeight || 126;
    // a tapped card lies on its side
    if (Math.abs(parseFloat(e?.style.transform.match(/rotate\(([-\d.]+)deg/)?.[1] ?? 0)) > 45) [w, h] = [h, w];
    return { x: at[0], y: at[1], w, h, pile: !!e?.classList.contains("zone-top") };
  }

  // what is written where a menu may go, as rectangles of the table: the steps, the words beside the stack, and the
  // words in the corner with the button under them. The menu keeps off them
  function written() {
    const table = stage.getBoundingClientRect();
    const k = table.width / 1440;
    return [...stage.querySelectorAll(".step, .stack-word, #ask > .second, #ask .words > *")].map((e) => {
      const r = e.getBoundingClientRect();
      return { left: (r.left - table.left) / k, top: (r.top - table.top) / k, w: r.width / k, h: r.height / k };
    });
  }

  // remembers where the permanents are, and puts the open menu beside its card: where it is, or where it lies on the
  // stack or is being cast, or where it was; else in the middle of the table under the card's name. What is being
  // resolved asks where it lies large, in the corner
  function placeWays(ctx) {
    const mine = new Set();
    for (const p of (ui.play?.board ?? ui.board)?.players ?? []) {
      for (const c of p.battlefield ?? []) {
        const r = cardRect(c.id, ctx);
        if (r) ui.lastAt.set(c.id, r);
        mine.add(c.id);
      }
      for (const c of p.hand_cards ?? []) mine.add(c.id);
    }
    const box = stage.querySelector(".ways");
    if (!box) return;
    // a card that lies in a pile of a graveyard or elsewhere has left the table
    const board = ui.play?.board ?? ui.board;
    const corner = ui.menuLines > 0 && ctx.resolving?.id === box.of;
    const stacked = [...(board?.stack ?? []).map((it) => it.card), board?.resolving?.card, ui.play?.ghost?.card].some((c) => c?.id === box.of);
    let card = (corner ? { ...ctx.resolving, w: 150, h: 210 } : null) ?? (mine.has(box.of) || stacked || ui.ways === box.of ? cardRect(box.of, ctx) : null) ?? ui.lastAt.get(box.of);
    if (!card) {
      card = { x: 720, y: 450, w: 0, h: 0 };
      const name = window.Table.cardsOf(ui.board ?? { players: [] }).get(box.of)?.name ?? ui.ask?.source?.name;
      if (name) box.prepend(el("div", "way-name", null, name));
    }
    const { left, top } = window.Mana.place(card, { w: box.offsetWidth, h: box.offsetHeight }, corner && ctx.resolving.about ? [...written(), ctx.resolving.about] : written(), corner);
    box.style.left = px(left);
    box.style.top = px(top);
  }

  // out of a match that was watched: back to the rounds
  function stopWatching() {
    const w = ui.watching;
    ui.watching = null;
    ui.board = null;
    ui.over = null;
    ui.screen = "main";
    clearTable();
    if (w.id === "tour") {
      invoke("tour_unwatch").catch(() => {});
      toTour();
      return;
    }
    invoke("limited_unwatch", { id: w.id }).catch(() => {});
    window.Limited.toRounds(host, w.id);
  }

  // back to the rounds of a tournament on a server
  function toTour() {
    window.Menus.state.ask = null;
    window.Menus.state.screen = "setup";
    ui.screen = "main";
    draw();
  }

  // a question or a board of a tournament has come: a match that is over gives way to the rounds, and whoever said
  // "Play" before it was there is taken to it
  function tourBoard() {
    if (!window.Menus.room.tour()) return;
    if (ui.over && ui.match?.over !== false) { clearTable(); window.Menus.state.screen = "setup"; ui.screen = "main"; }
    else if (ui.over) ui.over = null;
    if (window.Tour.wantTable) { window.Tour.wantTable = false; ui.screen = null; }
  }

  // the watcher's corner, where the button of a player would be: that it is watched, whose side is at the bottom, back
  function watchSign() {
    const box = el("div", "watching", { right: "24px", bottom: "22px", zIndex: 1600 });
    const back = el("button", "underlined watch-back", null, "Back");
    back.onclick = stopWatching;
    box.append(el("div", "word watch-word", { position: "static" }, "watching"), el("div", "word watch-name", { position: "static" }, ui.board.players[ui.board.me].name), back);
    return box;
  }

  function corner() {
    const out = [];
    const log = el("button", "corner word", { left: "24px", color: "var(--ink-soft)", zIndex: 1600 }, "Log");
    log.onclick = () => { ui.log = !ui.log; draw(); };
    if (ui.watching) return [log, watchSign()];
    const menu = el("button", "corner word", { left: "86px", color: "var(--ink-soft)", zIndex: 1600 }, "Menu");
    menu.onclick = () => { openMenu(); };
    out.push(log, menu);
    // taking back the last answer: at once, or after the others agreed (a room); and while they are asked, what came of it
    const undo = ui.ask?.undo;
    const words = { free: "Undo", ask: "Ask to undo", asking: "Asking…", refused: "Refused" };
    if (words[undo]) {
      const live = undo === "free" || undo === "ask";
      const b = el("button", "corner word" + (live ? "" : " dim"), { left: "160px", color: live ? "var(--ink-soft)" : "var(--ink-faint)", zIndex: 1600 }, words[undo]);
      b.disabled = !live;
      if (live) b.onclick = () => takeBack();
      out.push(b);
    }
    // given up (from the menu, or with its key), while whoever is thinking has not answered
    if (ui.conceded && mayConcede()) {
      const b = el("button", "corner word dim", { left: "160px", color: "var(--ink-faint)", zIndex: 1600 }, "Conceded");
      b.disabled = true;
      out.push(b);
    }
    // a puzzle can be begun again at any time
    const again = ui.puzzle && !ui.over;
    if (again) {
      const b = el("button", "corner word", { left: words[undo] ? "226px" : "160px", color: "var(--ink-soft)", zIndex: 1600 }, "Restart");
      b.onclick = () => restartPuzzle();
      out.push(b);
    }
    if (ui.status) out.push(el("div", "word refusal", { left: px((words[undo] ? 320 : 180) + (again ? 110 : 0)), bottom: "26px", top: "auto", fontSize: "19px", zIndex: 1600 }, ui.status));
    return out;
  }

  // takes back the last answer, if the question says it may be
  function takeBack() {
    if (ui.ask?.undo === "free" || ui.ask?.undo === "ask") sent("undo");
  }

  // ---- the deck of a player, with public decklists -----------------------------------------------------------------

  function gotList({ seat, list }) {
    if (ui.deck?.seat !== seat) return;
    ui.deck.list = list;
    draw();
  }

  // made once for a list and kept over the drawings, so that its pictures stay
  let deckMade = null;
  function deckWindow() {
    const p = ui.board.players[ui.deck.seat];
    if (!p) return [];
    if (deckMade?.list !== ui.deck.list) {
      const veil = window.Table.deckViewer(ui.deck.list, p.id === ui.board.me, p, ui.picture, ui.closeDeck);
      veil.dataset.win = "deck";
      deckMade = { list: ui.deck.list, veil };
    }
    return [deckMade.veil];
  }

  // a name too long for the title is set smaller
  function fitDeckTitle() {
    const head = stage.querySelector(".deck-title");
    if (!head) return;
    let size = 40;
    head.style.fontSize = px(size);
    while (head.offsetWidth > 1180 && size > 18) head.style.fontSize = px((size -= 2));
  }

  function overlay(build) {
    const veil = el("div", "overlay veil", { zIndex: 2100 });
    const inner = el("div", "inner");
    veil.append(inner);
    build(inner);
    return veil;
  }

  // ---- the log -----------------------------------------------------------------------------------------------------

  // the board says how many entries there are; the ones that are not read yet are asked for, one chunk after the other,
  // never sooner than the host allows
  function wantLog(board) {
    const total = board?.log_len;
    if (total == null) return;
    // fewer than were read: a new game
    if (total < ui.logs.length) { ui.logs = []; ui.logSeen = 0; ui.logFollow = true; }
    ui.logTotal = total;
    askLog();
  }

  function askLog() {
    const from = window.Log.missing(ui.logs, ui.logTotal);
    if (from < 0 || ui.logBusy) return;
    ui.logBusy = true;
    const ask = (ui.logAsk = (ui.logAsk ?? 0) + 1);
    const wait = Math.max(0, 70 - (Date.now() - ui.logAt));
    setTimeout(() => {
      ui.logAt = Date.now();
      // (in a room the answer comes as an event)
      invoke("game_log", { from }).then((chunk) => { if (chunk) gotLog(chunk); else setTimeout(() => { if (ui.logBusy && ui.logAsk === ask) { ui.logBusy = false; askLog(); } }, 3000); })
        .catch(() => { ui.logBusy = false; });
    }, wait);
  }

  function gotLog(chunk) {
    ui.logBusy = false;
    ui.logs = window.Log.merge(ui.logs, chunk);
    // a host that has no more of it (the game is another, or the host began anew) is not asked for the rest again
    ui.logTotal = chunk.entries?.length ? Math.max(ui.logTotal, chunk.total ?? 0) : ui.logs.length;
    if (ui.log || settings().log === "beside") draw();
    askLog();
  }

  // a line of the log: words, and players and cards that are named in their own ink; pointing at a card shows it
  function say(parts, where) {
    const out = el("span", "lg-line");
    for (const x of parts) {
      if (typeof x === "string") { out.append(document.createTextNode(x)); continue; }
      if (x.c != null) {
        const c = el("span", "lg-card", null, x.c);
        if (where) {
          c.onmouseenter = () => showCard(where, x, c);
          c.onmouseleave = () => hideCard(where);
        }
        out.append(c);
      } else out.append(el("span", "lg-who" + (x.me ? " me" : ""), null, x.p));
    }
    return out;
  }

  // the card that a name in the log is, as it is shown elsewhere: its picture, beside the log
  function showCard(where, x, from) {
    hideCard(where);
    const r = from.getBoundingClientRect(), s = stage.getBoundingClientRect();
    const k = s.width / 1440;
    const left = (r.left - s.left) / k < 720 ? 1010 : 70;
    const top = Math.min(520, Math.max(70, (r.top - s.top) / k - 140));
    const c = window.Table.card({ name: x.c, img: x.img }, 280, { x: left, y: top }, { layer: where, at: new Map(), lit: new Map(), marks: new Map(), picture: ui.picture });
    c.classList.add("lg-pic");
  }

  function hideCard(where) { where.querySelectorAll(".lg-pic").forEach((n) => n.remove()); }

  // one entry as a row: bright if it is new since the last answer, softer if not
  function row(line, parts, count, where) {
    const r = el("div", "lg-row" + (line.index >= ui.logSeen ? " new" : ""));
    if (count) r.append(el("span", "lg-n", null, count + " × "));
    r.append(say(parts, where));
    if (line.e.d) r.append(el("div", "lg-text", null, line.e.d));
    return r;
  }

  function spellBlock(node, where) {
    const b = el("div", "lg-block");
    const head = row(node.cast, node.cast.e.p, null, where);
    if (node.outcome) {
      const o = el("span", "lg-out " + node.outcome.kind, null, " — ");
      o.append(say(node.outcome.parts, where));
      head.firstChild.append(o);
    }
    b.append(head);
    if (node.below.length) {
      const under = el("div", "lg-below");
      for (const l of node.below) { const m = window.Log.merged(l.e, l.n ?? 1); under.append(row(l, m.parts, m.count, where)); }
      b.append(under);
    }
    return b;
  }

  function laterBlock(node, where) {
    const b = el("div", "lg-block");
    b.append(row(node.cast, node.cast.e.p, null, where));
    const under = el("div", "lg-below");
    for (const l of node.below) { const m = window.Log.merged(l.e, l.n ?? 1); under.append(row(l, m.parts, m.count, where)); }
    b.append(under);
    return b;
  }

  function nodeView(n, where) {
    if (n.type === "spell") return spellBlock(n, where);
    if (n.type === "later") return laterBlock(n, where);
    if (n.type === "combat") {
      const b = el("div", "lg-block lg-combat");
      for (const a of n.attacks) {
        const m = window.Log.merged(a.line.e, 1);
        const r = row(a.line, m.parts, a.n > 1 ? a.n : null, where);
        for (const bl of a.blocks) {
          const under = el("div", "lg-below");
          under.append(row(bl, bl.e.p, null, where));
          r.append(under);
        }
        if (a.unblocked) r.append(el("div", "lg-below lg-soft", null, "not blocked"));
        b.append(r);
      }
      for (const m of n.nodes) b.append(nodeView(m, where));
      return b;
    }
    const m = window.Log.merged(n.line.e, n.n);
    return row(n.line, m.parts, m.count, where);
  }

  // made anew only when there is more to read: late in a game it has thousands of lines
  let logMade = null;
  function logPanel() {
    if (logMade?.logs === ui.logs && logMade.seen === ui.logSeen) return logMade.veil;
    logMade = { logs: ui.logs, seen: ui.logSeen, veil: makeLog() };
    return logMade.veil;
  }

  function makeLog() {
    const veil = overlay((inner) => {
      inner.style.minHeight = "0";
      const scroll = el("div", "lg-scroll");
      const turns = window.Log.group(ui.logs);
      for (const t of turns) {
        if (t.head) {
          const h = el("div", "lg-turn");
          h.append(say(t.head.e.p));
          scroll.append(h);
        }
        for (const n of t.nodes) scroll.append(nodeView(n, inner));
      }
      if (!ui.logs.length) scroll.append(el("div", "lg-row"));
      scroll.onscroll = () => {
        ui.logTop = scroll.scrollTop;
        ui.logFollow = scroll.scrollHeight - scroll.clientHeight - scroll.scrollTop < 6;
      };
      inner.append(scroll);
      const shut = second("Close", () => { ui.log = false; draw(); });
      Object.assign(shut.style, { position: "absolute", right: "40px", top: "24px", left: "auto", bottom: "auto", width: "auto" });
      inner.append(shut);
    });
    veil.dataset.win = "log";
    return veil;
  }

  // the panel opens at the newest and follows it, unless it was scrolled away from the end
  function placeLog() {
    const scroll = stage.querySelector(".lg-scroll");
    if (!scroll) return;
    scroll.scrollTop = ui.logFollow ? scroll.scrollHeight : ui.logTop;
  }

  // the log at the side of the table: the last lines, the newest at the bottom
  function besideLog() {
    const box = el("div", "log-beside");
    const turns = window.Log.group(ui.logs);
    const flat = [];
    for (const t of turns) {
      if (t.head) flat.push([t.head, null]);
      const take = (n) => {
        if (n.type === "spell" || n.type === "later") { flat.push([n.cast, null]); n.below.forEach((l) => flat.push([l, l.n > 1 ? l.n : null])); }
        else if (n.type === "combat") { n.attacks.forEach((a) => { flat.push([a.line, a.n > 1 ? a.n : null]); a.blocks.forEach((b) => flat.push([b, null])); }); n.nodes.forEach(take); }
        else flat.push([n.line, n.n > 1 ? n.n : null]);
      };
      t.nodes.forEach(take);
    }
    for (const [l, n] of flat.slice(-14)) {
      const m = window.Log.merged(l.e, n ?? 1);
      const r = el("div", "lg-row" + (l.index >= ui.logSeen ? " new" : ""));
      if (m.count) r.append(el("span", "lg-n", null, m.count + " × "));
      r.append(say(m.parts));
      box.append(r);
    }
    return box;
  }

  let drawn = null;
  // the board of the game that is over
  let overBoard = null;
  // over the raised card too (raise.js), so that its point shows
  const aim = el("div", "aim", { zIndex: 5001 });

  // the main menu in front of the table; from a puzzle, the list of puzzles
  function openMenu() {
    if (ui.puzzle) {
      // a puzzle that is over is left for good; one that is not can be gone back to
      if (ui.over) leavePuzzle();
      window.Menus.state.ask = null;
      ui.screen = "main";
      window.Menus.openPuzzles();
      return;
    }
    window.Menus.state.screen = "main";
    window.Menus.state.ask = null;
    ui.screen = "main";
    draw();
  }

  // the rounds of a draft or sealed event in front of the table
  function openRounds(id) {
    window.Menus.state.ask = null;
    ui.screen = "main";
    window.Limited.toRounds(host, id);
  }

  // what the menus need of the window
  const host = {
    invoke, ui, draw: () => draw(), picture: ui.picture, look, checkedMark,
    stopWatching: () => stopWatching(),
    mayConcede: () => mayConcede() && !ui.conceded,
    concede: () => concede(),
    back: () => { ui.screen = null; draw(); },
    // from a sideboard to the next game: the table is cleared first, as for `nextGame`; if that fails everything is as
    // it was. With friends the game waits for them, and `words` stay until it comes
    nextWith: (call, words, friends = false) => {
      const { board, over, logs, logTotal, logSeen, logFollow, screen } = ui;
      clearTable();
      ui.status = words;
      ui.screen = null;
      draw();
      return call().then(() => {
        if (!friends) { ui.status = ""; draw(); }
      }).catch((e) => {
        Object.assign(ui, { board, over, logs, logTotal, logSeen, logFollow, screen, status: "" });
        draw();
        throw e;
      });
    },
    // the next game of a match with friends has begun while the one before was still on the table
    nextBegins: () => {
      if (!ui.over) return;
      if (ui.board === overBoard) ui.board = null;
      concedeOver();
      Object.assign(ui, { over: null, won: false, status: "", stopWin: null, logs: [], logTotal: 0, logSeen: 0, logFollow: true });
      ui.lastAt.clear();
    },
    // a puzzle begins, or begins again; `panel`: what it asks is shown first
    puzzle: (id, panel) => {
      fresh();
      ui.pzPanel = panel;
      return invoke("start_puzzle", { id }).then((r) => { setPuzzle(r.puzzle); ui.screen = null; draw(); })
        .catch((e) => { ui.pzPanel = null; throw e; });
    },
    // a new match: the table is cleared first, since its first question can come before the answer does
    start: (setup) => {
      fresh();
      return invoke("start", { setup }).then(() => { ui.screen = null; draw(); });
    },
    // the person's match of a draft or sealed event
    play: (id) => {
      fresh();
      return invoke("limited_play", { id }).then(() => { ui.screen = null; draw(); });
    },
  };

  // as for a game that has not been played
  function fresh() {
    clearTable();
    ui.match = null; ui.stops = null;
  }

  function setPuzzle(p) {
    ui.puzzle = p ?? null;
    if (p) window.Puzzles.left(p.id);
  }

  // begins a puzzle from the table; why it could not is said in the corner
  const beginPuzzle = (id, panel) => host.puzzle(id, panel).catch((e) => { ui.status = String(e); draw(); });
  const restartPuzzle = () => beginPuzzle(ui.puzzle.id, null);

  // the next one of the same set that is not solved; after the last one, the list
  function nextPuzzle() {
    const { id } = ui.puzzle;
    invoke("puzzles").then((all) => {
      const to = window.Puzzles.next(all, id);
      if (to) beginPuzzle(to, "start");
      else openMenu();
    }).catch((e) => { ui.status = String(e); draw(); });
  }

  function leavePuzzle() {
    invoke("quit_match").catch(() => {});
    clearTable();
  }

  // the goal in place of "Your turn", if a puzzle is played and it is yours
  function goalShown() {
    const text = window.Puzzles.turnGoal(ui.puzzle, ui.play?.board ?? ui.board);
    return text && { text, show: () => { ui.pzPanel = "goal"; ui.ways = null; ui.close = null; draw(); } };
  }

  function closePuzzlePanel() {
    ui.pzPanel = null;
    autoOrder(ui.ask);
    draw();
  }

  // nothing on the table, and nothing in the log
  function clearTable() {
    ui.puzzle = null; ui.pzPanel = null;
    concedeOver();
    ui.board = null; ui.stopWin = null; ui.deck = null; ui.claude = null; ui.lists = false; ui.ask = null; ui.over = null; ui.status = ""; ui.logs = []; ui.logTotal = 0; ui.logSeen = 0; ui.logFollow = true;
    ui.lastAt.clear();
  }

  // ---- giving up ----------------------------------------------------------------------------------------------

  // whether there is a game to give up: a puzzle is left instead, and who is out of the game has nothing to give up
  const mayConcede = () => !!ui.board && !ui.over && !ui.puzzle && !ui.watching && !ui.board.players[ui.board.me]?.lost;

  function askConcede() {
    if (!mayConcede() || ui.conceded) return;
    ui.question = { concede: true, text: "Concede the game?", yes: "Concede", no: "Stay", go: concede };
    draw();
  }

  // the others play on, and this window watches them. Whoever is thinking answers first: until then it says "Conceded"
  function concede() {
    if (!mayConcede()) return draw();
    Object.assign(ui, { conceded: true, ask: null, stopWin: null, ways: null, many: null, ordering: null, close: null });
    draw();
    const failed = (e) => { ui.conceded = false; ui.status = String(e); draw(); };
    if (window.Menus.room.in()) return invoke("concede").then((sent) => { if (sent === false) failed("The host can't be reached."); }).catch(failed);
    // a match of a draft or sealed event on this computer counts the game itself
    return invoke("limited_concede").catch(() => null).then((mt) => {
      if (!mt) return invoke("concede");
      concedeOver();
      Object.assign(ui, { over: "You conceded.", won: false, match: mt });
      draw();
    }).catch(failed);
  }

  // the game that was given up, or could have been, is over
  function concedeOver() {
    ui.conceded = false;
    if (ui.question?.concede) ui.question = null;
  }

  // the next game of a match with friends begins when its own people say so
  function nextOnline() {
    clearTable();
    ui.status = "Waiting for the next game…";
    draw();
    invoke("online_ready", { ready: true }).catch((e) => { ui.status = String(e); draw(); });
  }

  function nextGame() {
    clearTable();
    ui.status = "Shuffling…";
    draw();
    invoke("next_game").then(() => { ui.status = ""; draw(); }).catch((e) => { ui.status = String(e); draw(); });
  }

  // what came out of the check of an online match, under the banner or where a draft ends; `event`: of all its matches
  function checkedMark(event) {
    if (!ui.checked) return null;
    ui.checked.seen = true;
    return checkedBox(event);
  }

  function checkedBox(event) {
    const { kind, head, lines } = window.Online.checkedWords(ui.checked, event);
    const box = el("div", `checked ${kind}`, { zIndex: 1700 });
    box.setAttribute("role", "status");
    box.append(el("div", "checked-head", null, head), ...lines.map((l) => el("div", "checked-line", null, l)));
    return box;
  }

  // a match that doesn't add up is said wherever the player is by then, until it is clicked away
  function checkedLate() {
    if (!ui.checked?.wrong?.length || ui.checked.seen || ui.gone || ui.link === "away") return null;
    const box = checkedBox(ui.checked.event);
    box.classList.add("late");
    box.onclick = () => { ui.checked = null; draw(); };
    return box;
  }

  // who has won how many games of the match, under the banner
  function score() {
    const mt = ui.match;
    if (!mt || mt.games < 2) return null;
    const text = mt.names.map((n, i) => `${n} ${mt.wins[i]}`).join("   ");
    return el("div", "score whose", { zIndex: 1700 }, text);
  }

  // what the table showed at the last drawing, for the cards to move from (motion.js)
  let before = null;

  // where the cards of a board belong, for the table's motion: whose each is, whose graveyard it lies in, which are tokens
  function belonging(board) {
    const owner = new Map(), yards = new Map(), tokens = new Set(), held = new Map();
    for (const p of board?.players ?? []) {
      for (const c of [...(p.battlefield ?? []), ...(p.me ? p.hand_cards ?? [] : [])]) { owner.set(c.id, p.id); if (c.token) tokens.add(c.id); }
      for (const c of p.graveyard ?? []) yards.set(c.id, p.id);
      held.set(p.id, p.hand ?? 0);
    }
    for (const it of board?.stack ?? []) if (it.card?.id != null && it.who != null) owner.set(it.card.id, it.who);
    return { owner, yards, tokens, held };
  }

  // who is away now: from what the room says (the host does not say for how long: this window counts)
  function setAway(list) {
    ui.away = list ?? [];
    ui.awayClock.set(ui.away, Date.now());
    if (window.Menus.room.server()) ui.onRemove = (pid, name) => { const who = awaySaid(pid); if (who) window.Menus.room.removeAway(who.seat, name); };
    else ui.onRemove = window.Menus.room.host() ? (pid, name) => window.Menus.room.removeAsk(pid, name) : null;
  }

  // what a server's table says of a player of this board who is away
  const awaySaid = (pid) => window.Menus.room.away(ui.board?.players.find((p) => p.id === pid)?.name, Date.now());

  // the veil over everything while this person's own connection is cut, or the room is over for them
  function veil() {
    const cold = ui.link === "away" || ui.gone;
    stage.classList.toggle("cold", !!cold);
    if (!cold) return null;
    const v = el("div", "veil");
    if (ui.gone) {
      v.append(el("div", "cold-word words", null, window.Online.goneWords(ui.gone)));
      const leave = el("button", "cold-leave underlined", null, "Leave");
      leave.onclick = () => { ui.gone = null; ui.link = null; ui.away = []; ui.board = null; ui.over = null; ui.ask = null; window.Menus.room.over(); openMenu(); };
      v.append(leave);
    } else {
      v.append(el("div", "cold-word", null, "Reconnecting"));
      const leave = el("button", "cold-leave underlined", null, "Leave");
      leave.onclick = () => { ui.link = null; window.Menus.room.leave(); };
      v.append(leave);
    }
    return v;
  }

  function draw() {
    drawScreen();
    const late = checkedLate();
    if (late) stage.append(late);
    // a question over the table or the menus, and the veil over all of it
    if (ui.question) {
      const q = ui.question;
      stage.append(window.Menus.questionLayer(q, () => { ui.question = null; }));
    }
    const v = veil();
    if (v) {
      stage.append(v);
      // a long reason is set smaller until it fits
      const words = v.querySelector(".cold-word.words");
      if (words) {
        Object.assign(words.style, { left: px(50), width: px(1340) });
        let size = parseFloat(getComputedStyle(words).fontSize);
        while (words.scrollWidth > words.clientWidth && size > 28) words.style.setProperty("font-size", px((size -= 2)), "important");
      }
    }
  }

  function drawScreen() {
    if (ui.screen) {
      before = null;
      ui.arrowsSeen = null;
      // a card looked at closely stays as long as the screen does
      if (ui.close && ui.close.on !== window.Menus.state.screen) ui.close = null;
      window.Menus.draw(stage, host);
      stage.append(...closeUp());
      fitClose();
      window.Motion.screen(stage, window.Menus.state.screen);
      return;
    }
    window.Motion.table();
    ui.play = play();
    ui.goal = goalShown();
    ui.menuLines = cornerLines(ui.ask);
    drawn = window.Table.draw(stage, ui);
    // once the time of a tournament's round is over: how many turns are left
    const turns = window.Menus.room.tour() && !ui.watching && !ui.over ? window.Tour.turnsWords(window.Tour.state?.more_turns) : null;
    if (turns) stage.append(el("div", "mword away-text tour-turns", { left: "26px", top: "306px" }, turns));
    aim.replaceChildren();
    const spread = spreadView();
    const deck = ui.deck?.list && ui.lists && ui.board ? deckWindow() : [];
    stage.append(aim, ...(spread ? [spread] : []), askPanel(), ...waysOf(), ...corner(), ...deck, ...closeUp());
    fitDeckTitle();
    fitClose();
    placeWays(drawn);
    if (ui.over) {
      // who won, struck across the table
      stage.append(el("div", "banner whose" + (ui.won ? " won" : ""), { zIndex: 1700 }, ui.over.replace(/\.$/, "")));
      const sc = score();
      if (sc) stage.append(sc);
      const ck = checkedMark(ui.checked?.event);
      if (ck) stage.append(ck);
    }
    if (ui.log) { stage.append(logPanel()); placeLog(); }
    else if (settings().log === "beside" && ui.logs.length) stage.append(besideLog());
    if (ui.pzPanel && ui.puzzle) stage.append(window.Puzzles.panel(ui.puzzle, ui.pzPanel === "goal", closePuzzlePanel));
    // the motion: only what changed since the last drawing looks as if it came from elsewhere
    ui.arrowsSeen = drawn.arrowKeys;
    window.Motion.arrows(stage);
    window.Motion.windows(stage);
    before = window.Motion.glide(stage, before, belonging(ui.play?.board ?? ui.board));
  }

  // the board with nobody asked: no question, and the name of who is waited for in place of whose turn it is
  function watching(w) {
    ui.ask = null;
    ui.picks = [];
    ui.plan = [];
    ui.many = null;
    ui.ways = null;
    ui.ordering = null;
    const who = w.waiting?.name;
    said(w);
    const away = who != null && (w.away ?? []).includes(w.waiting.id);
    wantLog(w.board);
    setAway(w.away);
    // a match of the others, watched: both hands are face down and nothing is yours
    ui.watching = w.watching ?? null;
    if (!ui.watching) checkedPast();
    ui.board = { ...(ui.watching ? window.Online.backs(w.board) : w.board), watching: !!ui.watching, waiting: who == null ? null : away ? `${who} is away` : `Waiting for ${who}` };
    ui.status = "";
    draw();
  }

  // what a message says of Claude's seats and of public decklists: what it does not say is no longer so
  function said(message) {
    ui.claude = message.claude ?? null;
    ui.lists = !!message.lists;
    if (!ui.lists) ui.deck = null;
  }

  // another game has begun: the check of the match before is done with, unless nobody has seen what is wrong
  function checkedPast() {
    if (ui.checked && (ui.checked.seen || !ui.checked.wrong?.length)) ui.checked = null;
  }

  // a new question: what combat starts from
  function asked(a) {
    ui.watching = null;
    checkedPast();
    setAway(a.away);
    ui.ask = a;
    said(a);
    setPuzzle(a.puzzle);
    ui.board = a.board;
    wantLog(a.board);
    ui.picks = (a.picked ?? []).slice();
    ui.plan = (a.planned ?? []).slice();
    ui.many = null;
    ui.n = null;
    ui.ways = null;
    ui.ordering = null;
    ui.query = "";
    ui.spreadTop = 0;
    ui.peek = false;
    if (a.stops) ui.stops = a.stops;
    if (a.asks !== "Attack") ui.at = null;
    // the first attacker that can be blocked is picked, as Java does
    const blocked = new Set(ui.plan.map(([, at]) => at));
    const open = (a.blocks ?? []).flatMap((o) => o.attackers).sort((x, y) => x - y);
    ui.sel = open.find((x) => !blocked.has(x)) ?? open[0] ?? null;
    if (a.refused) {
      ui.noteUntil = Date.now() + 4500;
      setTimeout(draw, 4600);
    }
    autoOrder(a);
  }

  // triggers that are one and the same ability: their order cannot matter, so it is not asked
  function autoOrder(a) {
    if (a?.same && shape(a) === "stack") setTimeout(() => ui.ask === a && reply(window.Order.answer(a.choices.map((c) => c.i))), 0);
  }

  listen("ask", (e) => {
    if (window.Menus.room.playing() && window.Menus.state.screen === "setup") ui.screen = null;
    // a card dropped on the battlefield is done once what it needs is chosen: no "Play" or "Cast" to click
    tourBoard();
    const a = e.payload;
    if (dropped != null && a?.trying?.confirm && a.trying.preview?.card === dropped) {
      dropped = null;
      invoke("confirm", { q: a.q }).catch(() => {});
      return;
    }
    if (a?.priority && !a.trying) dropped = null;
    asked(e.payload);
    ui.status = "";
    draw();
  });
  // while somebody else is asked: the board as it is, and who is waited for where whose turn it is is said
  listen("watch", (e) => {
    if (window.Menus.room.playing() && window.Menus.state.screen === "setup") ui.screen = null;
    // a match of the others: its table in place of the rounds
    if (e.payload.watching && !ui.watching) { clearTable(); ui.screen = null; }
    else if (!e.payload.watching) tourBoard();
    watching(e.payload);
  });
  // a tournament on a server: how it is now
  listen("tour", (e) => {
    // another round: what was on the table is done with
    if (window.Tour.told(e.payload) && ui.over) { clearTable(); window.Menus.state.screen = "setup"; ui.screen = "main"; }
    draw();
  });
  // the watched match is over
  listen("tour_watch_over", () => { if (ui.watching?.id === "tour") stopWatching(); });
  // the match, or all those of an event, played again on this computer
  listen("checked", (e) => {
    ui.checked = { ...e.payload, event: window.Menus.room.event() };
    draw();
  });
  // entries of the log that a room's host sent
  listen("log", (e) => gotLog(e.payload));
  // a deck that a room's host sent, and that the key for Claude has been tried
  listen("list", (e) => gotList(e.payload));
  listen("claude", () => window.Menus.askClaude());
  // the room: who sits where (menus.js draws the table before a game and between games)
  listen("room", (e) => { ui.puzzle = null; ui.pzPanel = null; window.Menus.room.room(e.payload); });
  listen("welcome", (e) => window.Menus.room.welcome(e.payload));
  listen("verdict", (e) => window.Menus.room.verdict(e.payload));
  // who is away, said to somebody who is asked
  listen("away", (e) => { setAway(e.payload); draw(); });
  // somebody in the room asks to take an answer back, or the asking is over
  listen("undo_asked", (e) => {
    const by = e.payload;
    if (by) ui.question = { undo: true, text: `${by} asks to undo`, yes: "Allow", no: "Refuse", go: () => invoke("undo_vote", { allow: true }).catch(() => {}), nogo: () => invoke("undo_vote", { allow: false }).catch(() => {}) };
    else if (ui.question?.undo) ui.question = null;
    draw();
  });
  // this person's own connection: cut and restored, or the room is over for good
  listen("link", (e) => { ui.link = e.payload === "away" ? "away" : null; draw(); });
  listen("gone", (e) => {
    ui.link = null;
    if (window.Menus.room.refused(window.Online.goneWords(e.payload))) return;
    ui.gone = e.payload;
    draw();
  });
  // a deck file dropped on the window goes to the deck builder's import
  listen("tauri://drag-drop", (e) => {
    if (ui.screen && window.Menus.state.screen === "decks") window.Decks.dropped(e.payload?.paths);
  });
  // a match between computers of a draft or sealed event is in
  // (and, of an event with friends, everything that goes on in it)
  listen("limited", (e) => window.Limited.pushed(host, e.payload));
  // a newer version was downloaded in the background
  listen("update", (e) => window.Menus.updated(e.payload));
  // where the look for a newer version is: checking, downloading, up to date
  listen("update_state", (e) => window.Menus.updating(e.payload));
  listen("over", (e) => {
    concedeOver();
    ui.ask = null;
    said({});
    ui.ordering = null;
    ui.lastAt.clear();
    ui.board = e.payload.view;
    overBoard = ui.board;
    wantLog(ui.board);
    ui.over = e.payload.text;
    ui.won = e.payload.won;
    ui.match = e.payload.match ?? null;
    setPuzzle(e.payload.puzzle);
    draw();
  });

  // while a target is chosen, a hot arrow goes from the spell to whatever the pointer is on
  stage.addEventListener("mousemove", (e) => {
    const a = ui.ask;
    if (!drawn?.ghostAt || a?.asks !== "Target") return;
    const box = stage.getBoundingClientRect();
    const scale = box.width / 1440;
    let to = [(e.clientX - box.left) / scale, (e.clientY - box.top) / scale];
    const over = e.target.closest?.(".can");
    if (over?.dataset.id != null) to = drawn.at.get(Number(over.dataset.id)) ?? to;
    else if (over?.dataset.player != null) to = drawn.lives.get(Number(over.dataset.player)) ?? to;
    const from = drawn.ghostAt;
    if (Math.hypot(to[0] - from[0], to[1] - from[1]) < 40) { aim.replaceChildren(); return; }
    const bend = [(from[0] + to[0]) / 2 - (to[1] - from[1]) * 0.18, (from[1] + to[1]) / 2 + (to[0] - from[0]) * 0.18];
    aim.innerHTML = `<svg width="1440" height="900" viewBox="0 0 1440 900" aria-hidden="true" style="position:absolute;left:0;top:0">${window.Skin.arrow(from, bend, to, 11, "hot")}</svg>`;
  });

  // the keys of what can be done with the keyboard, as the settings bind them (settings.js has the same list)
  const KEYS = { molten: "Space", back: "Esc", undo: "Ctrl+Z", passturn: "Ctrl+E", attackall: "Ctrl+A", log: "L", peek: "Z", concede: "Ctrl+Q" };

  // the name of a key press as the settings write it: `Ctrl+Q`, `Space`, `Esc`, `L`
  function keyName(e) {
    const base = { " ": "Space", Escape: "Esc" }[e.key] ?? (e.key.length === 1 ? e.key.toUpperCase() : e.key);
    if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return null;
    return [e.ctrlKey || e.metaKey ? "Ctrl" : "", e.altKey ? "Alt" : "", e.shiftKey && e.key.length > 1 ? "Shift" : "", base].filter(Boolean).join("+");
  }
  window.keyName = keyName;

  // everyone's attack at once: each creature that can, at whom is picked (or the only one there is)
  function attackAll() {
    const a = ui.ask;
    if (a?.asks !== "Attack") return;
    const keyOf = targetKey;
    const targets = new Map();
    for (const c of a.choices) if (c.at) targets.set(keyOf(c.at), c.at);
    const at = targets.size === 1 ? [...targets.keys()][0] : ui.at;
    if (!at) { ui.status = "Pick whom to attack first."; draw(); return; }
    const chosen = new Map();
    for (const c of a.choices) if (c.at && keyOf(c.at) === at && !chosen.has(c.card)) chosen.set(c.card, c.i);
    ui.picks = [...chosen.values()];
    draw();
  }

  // the keys: the molten button, taking back, and what the settings bind
  window.addEventListener("keydown", (e) => {
    // while what a puzzle asks is open, Enter and Escape close it and no other key acts
    if (ui.pzPanel && !ui.screen) {
      if (e.ctrlKey || e.metaKey) return;
      e.preventDefault();
      const back = (settings().keys?.back ?? KEYS.back) === keyName(e);
      if ((e.key === "Enter" || e.key === "Escape" || back) && !e.repeat && ui.puzzle) closePuzzlePanel();
      return;
    }
    if (ui.screen) {
      if (ui.close) {
        e.preventDefault();
        if (e.key === "Escape" || e.key === "Enter" || keyName(e) === (settings().keys?.back ?? KEYS.back)) { ui.close = null; draw(); }
        return;
      }
      if (window.Menus.key(e)) e.preventDefault();
      return;
    }
    // nor does any key act on the table behind this question
    if (ui.question?.concede) {
      e.preventDefault();
      const yes = e.key === "Enter";
      if (e.repeat || !(yes || e.key === "Escape")) return;
      const q = ui.question;
      ui.question = null;
      if (yes) q.go();
      else draw();
      return;
    }
    const typing = e.target?.tagName === "INPUT";
    const name = keyName(e);
    if (!name) return;
    const bound = { ...KEYS, ...(settings().keys ?? {}) };
    const does = (what) => name === bound[what] || (what === "molten" && e.key === "Enter") || (what === "back" && e.key === "Escape");
    // what is typed to find a name goes there, except that Escape still closes what is open
    if (typing && e.key !== "Escape") return;
    // with the log open the keys of the log scroll it, and Enter and Space do not answer what is behind it
    const scroll = ui.log ? stage.querySelector(".lg-scroll") : null;
    const move = scroll && { PageUp: -0.9, PageDown: 0.9 }[e.key];
    if (scroll && (move || e.key === "Home" || e.key === "End")) {
      e.preventDefault();
      if (move) scroll.scrollBy(0, move * scroll.clientHeight);
      else scroll.scrollTop = e.key === "Home" ? 0 : scroll.scrollHeight;
      return;
    }
    if (does("molten") && (ui.log || ui.deck)) return;
    if (does("molten")) {
      // the window that orders cards, and the first line of a menu of two things, unless a button has the keys itself
      const free = !ui.close && !e.target.closest?.("button");
      const button = stage.querySelector((ui.close ? ".closeup" : "#ask") + " .act:not([disabled])") ??
        (free ? stage.querySelector(".order-window .enter, .way.first") : null);
      if (button) { e.preventDefault(); button.click(); }
    } else if (does("back")) {
      if (ui.close) { ui.close = null; draw(); }
      else if (ui.many) { ui.many = null; draw(); }
      else if (ui.peek) { ui.peek = false; draw(); }
      else if (ui.ordering) { ui.ordering = null; draw(); }
      else if (ui.ways != null) { ui.ways = null; draw(); }
      else if (ui.deck) ui.closeDeck();
      else if (ui.stopWin != null) ui.closeStops();
      else if (ui.zone != null) ui.closeZone();
      else if (ui.log) { ui.log = false; draw(); }
      else if (ui.ask?.trying) cancel();
      else if (ui.watching) stopWatching();
      else { openMenu(); }
    } else if (does("undo")) {
      e.preventDefault();
      takeBack();
    } else if (does("passturn")) {
      if (ui.ask?.priority) { e.preventDefault(); sent("pass_turn"); }
    } else if (does("attackall")) {
      e.preventDefault();
      attackAll();
    } else if (does("log")) {
      ui.log = !ui.log; draw();
    } else if (does("peek")) {
      if (ui.ask && (ui.ordering || ["spread", "stack"].includes(shape(ui.ask)))) { ui.peek = !ui.peek; draw(); }
    } else if (does("concede")) {
      e.preventDefault();
      if (ui.over) return;
      if (ui.puzzle) { leavePuzzle(); ui.screen = "main"; window.Menus.openPuzzles(); return; }
      askConcede();
    }
  });

  // the time somebody is away runs on, without the table being drawn again
  setInterval(() => {
    for (const e of stage.querySelectorAll("[data-away]")) {
      const t = ui.awayText(Number(e.dataset.away));
      if (t && e.textContent !== t) e.textContent = t;
    }
    // and the clocks of a server's screens
    window.Tour.tick();
  }, 1000);

  let resized = 0;
  window.addEventListener("resize", () => {
    fit();
    // and once it has its new size, the steel as sharp and as wide as it needs
    clearTimeout(resized);
    resized = setTimeout(draw, 250);
  });
  fit();
  draw();
  window.Menus.load(host);
  invoke("current").then((a) => {
    if (a) ui.match = a.match ?? null;
    if (a?.over) {
      // the game was over before the window was reloaded
      ui.over = a.over;
      ui.won = a.won;
      ui.board = a.board;
      setPuzzle(a.puzzle);
      wantLog(a.board);
      ui.screen = null;
      draw();
    } else if (a?.watch) { watching(a.watch); ui.screen = null; }
    else if (a) { asked(a); ui.screen = null; draw(); }
    resumeEvent();
  });

  // a window that is reloaded in a room, or in a draft or sealed event with friends, finds its way back to it
  async function resumeEvent() {
    const view = await invoke("room_state").catch(() => null);
    if (view?.tour) {
      const state = await invoke("tour_current").catch(() => null);
      if (state) window.Tour.told(state);
      window.Menus.room.resume(view, view);
      return;
    }
    if (!view) return;
    window.Menus.room.resume(view, view);
    if (!view.limited) {
      // a game that is played is on the table already
      if (ui.board) { setAway(ui.away); ui.screen = null; }
      draw();
      return;
    }
    const p = await invoke("limited_current").catch(() => null);
    if (!p) return;
    // at its match, what `current` answered is on the table already
    if (p.playing || ui.watching) { ui.screen = null; draw(); }
    window.Limited.pushed(host, { ...p, begins: false });
  }
})();
