// Playing online with friends, as the window reads it: the code that is typed, what a room asks of its people, who is
// waited for, who is away and for how long, and the words for a table that is over. Nothing here draws or talks to the
// app: these are the functions that decide (and `ui/online.test.js` tests them).
"use strict";

(() => {
  const LEN = 10;
  const SLOT = /([0-9A-Z]{5})[-\s]?([0-9A-Z]{5})/;

  // what is typed or pasted becomes the letters of a code: the letters O, I and L, which a code never has, are read as
  // 0, 1 and 1
  function normalize(text) {
    return String(text ?? "").toUpperCase().replace(/[^0-9A-Z]/g, "").replace(/O/g, "0").replace(/[IL]/g, "1").slice(0, LEN);
  }

  // a code in what was pasted, with the dash or without it, even among other words
  function pasted(text) {
    const up = String(text ?? "").toUpperCase().replace(/O/g, "0").replace(/[IL]/g, "1");
    const found = SLOT.exec(up);
    return found ? found[1] + found[2] : normalize(text);
  }

  // the code as it is written for others: two groups of five
  const written = (text) => {
    const code = normalize(text);
    return code.length > 5 ? `${code.slice(0, 5)}-${code.slice(5)}` : code;
  };

  // how far the crack burns: a whole code is as far as it goes
  const heat = (code) => Math.min(code.length, LEN) / LEN;
  const whole = (code) => code.length === LEN;

  // ---- a server's address: "RFS1-<52 of its key>[-<10 of a table's code>]-<6 that check it>" --------------------------

  const SERVER_LEN = 62, TABLE_LEN = 72;
  const clean = (text) => String(text ?? "").toUpperCase().replace(/[^0-9A-Z]/g, "").replace(/O/g, "0").replace(/[IL]/g, "1");

  // the address in what was typed or pasted, as its letters without the dashes, whole or not; null if there is none
  function address(text) {
    const up = String(text ?? "").toUpperCase();
    const at = up.search(/R[\s-]*F[\s-]*S[\s-]*[1IL]/);
    if (at < 0) return null;
    // line breaks and spaces inside it do not count, words behind a whole one do
    let out = "";
    for (const part of up.slice(at).split(/\s+/)) {
      out += clean(part);
      if (out.length === SERVER_LEN || out.length >= TABLE_LEN) break;
    }
    return out.slice(0, TABLE_LEN);
  }

  // whether that is as long as a server's address or a table's (the app checks the rest of it)
  const wholeAddress = (a) => a?.length === SERVER_LEN || a?.length === TABLE_LEN;

  // a table's address as it is shown: the ten letters of its code; a server's by its ends; what is being typed by its end
  function shortAddress(text) {
    const a = address(text) ?? clean(text);
    if (a.length === TABLE_LEN) return `${a.slice(56, 61)}\u2026${a.slice(61, 66)}`;
    if (a.length === SERVER_LEN) return `${a.slice(0, 5)}\u2026${a.slice(-5)}`;
    return a.length > 16 ? `\u2026${a.slice(-16)}` : a;
  }

  // the name of the server that an address is of, among those that were added; null if it was not
  function serverName(text, list) {
    const key = (t) => (address(t) ?? "").slice(4, 56);
    const k = key(text);
    return k.length === 52 ? (list ?? []).find((s) => key(s.address) === k)?.name ?? null : null;
  }

  // "0:42", "12:05"
  function clock(ms) {
    const s = Math.max(0, Math.floor(ms / 1000));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  }

  // how long each seat has been away, as this window saw it: the host does not say, and nothing is kept of the time
  // once somebody is back
  function tracker() {
    const since = new Map();
    return {
      // the seats that are away now
      set(ids, now) {
        const away = new Set(ids);
        for (const id of [...since.keys()]) if (!away.has(id)) since.delete(id);
        for (const id of away) if (!since.has(id)) since.set(id, now);
      },
      text(id, now) { return since.has(id) ? `away ${clock(now - since.get(id))}` : null; },
      any() { return since.size > 0; },
      clear() { since.clear(); },
    };
  }

  // the kinds of game that have room for the people who sit now (the others are dim and cannot be chosen)
  const fits = (kind, persons) => persons <= (kind.opponents ?? 1) + 1;

  // the people at the table: every seat that holds somebody
  const persons = (view) => (view?.seats ?? []).filter((s) => s.who === "person").length;
  const sitting = (view) => (view?.seats ?? []).filter((s) => s.who === "person" || s.who === "computer").length;

  // what the host waits for before the match can begin: the name of the friend, "a friend" for a seat that is open or
  // for too few players, or nothing: the game can start. `deckOk` is whether the host's own deck fits.
  function waitingFor(view, deckOk) {
    if (!view) return { start: false, text: "" };
    if (!deckOk) return { start: false, text: "" };
    const seats = view.seats;
    const late = seats.find((s, i) => s.who === "person" && i !== view.you && !s.ready);
    if (late) return { start: false, text: `waiting for ${late.name}` };
    if (seats.some((s) => s.who === "open") || sitting(view) < 2) return { start: false, text: "waiting for a friend" };
    return { start: true, text: "" };
  }

  // after a game: everybody says "Next"; those who have not are waited for
  function nextWaiting(view) {
    const late = view.seats.find((s, i) => s.who === "person" && i !== view.you && !s.ready);
    return late ? `waiting for ${late.name}` : "";
  }

  // what a seat of the room looks like to the person at this window
  function seatKind(seat, isHost) {
    if (seat.who === "open") return isHost ? "open-host" : "open";
    if (seat.who === "nobody") return isHost ? "nobody-host" : "nobody";
    if (seat.who === "computer") return isHost ? "computer-host" : "computer";
    if (seat.away) return "away";
    return seat.ready ? "ready" : "choosing";
  }

  // the table that can be gone back to: "Mara's table", "Commander, turn 9"
  function goBack(saved, kinds) {
    if (!saved) return null;
    const kind = (kinds ?? []).find((k) => k.key === saved.kind)?.name ?? { draft: "Draft", sealed: "Sealed", tournament: "Tournament" }[saved.kind] ?? "";
    const turn = saved.turn > 0 ? `turn ${saved.turn}` : "";
    return { title: saved.table ? `${saved.table}'s table` : "Your last table", line: [kind, turn].filter(Boolean).join(", ") };
  }

  // why a room is over for this person, in a few words
  function goneWords(gone) {
    const table = gone?.table || "The host";
    switch (gone?.why) {
      case "closed": return `${table} closed the table`;
      case "removed": return "You were removed from the game";
      case "left": return "You left";
      case "elsewhere": return "You came back from another place";
      case "full": return "The table is full";
      case "begun": return "That game has already begun";
      default:
        // the host answers, and the seat is not there any more
        if (/does not know you/.test(gone?.why ?? "")) return "You are no longer at the table";
        return gone?.why ? String(gone.why).replace(/\.$/, "") : "The table is closed";
    }
  }

  // the question before a running online game is left
  function leaveText(isHost, event = false) {
    if (event) return isHost ? "Close the table? It ends for everybody." : "Leave for good? You lose the matches that are left.";
    return isHost ? "Close the table? The game ends for everybody." : "Leave the game? You lose it.";
  }

  // the words of a join that failed (the app says them already); anything else is no connection
  const refusal = (e) => (typeof e === "string" && e.length < 100 ? e : "No connection");

  // a board that is watched has only the number of each hand: as many cards as that, face down
  const backs = (board) => ({
    ...board,
    players: board.players.map((p, i) => ({
      ...p,
      hand_cards: p.hand_cards?.length ? p.hand_cards : Array.from({ length: p.hand ?? 0 }, (_, k) => ({ id: 90000000 + i * 1000 + k, hidden: true })),
    })),
  });

  // what a window does when the app says how a draft or sealed event with friends is now (`p`, the `limited` event).
  // `at` is where the window is: `watching` a match, on the `table`, building or drafting the event's `deck`, on its
  // `rounds`, at the `room` or the start screen before it, or `elsewhere` in the menus. `fresh`: not heard of before
  function eventStep(p, at, fresh) {
    if (p.watch_over) return at === "watching" ? "unwatch" : "none";
    if (p.begins) return "match";
    if (at === "watching") return "none";
    if (at === "table") return "table";
    if (at === "deck") return "deck";
    if (at === "rounds") return "rounds";
    return at === "room" || (fresh && at !== "elsewhere") ? "follow" : "none";
  }

  // what this computer found when it played a match again, or all those of an event (src/online/witness.rs)
  function checkedWords(c, event) {
    const wrong = c.wrong ?? [], illegal = c.illegal ?? [];
    const kind = wrong.length ? "bad" : illegal.length || c.unknown ? "odd" : "fine";
    const checked = event ? "Matches checked" : "Match checked";
    const head = kind === "bad" ? `${event ? "A" : "This"} match doesn't add up`
      : c.unknown ? `Couldn't check ${event ? "every" : "the"} match` : checked;
    const lines = [...wrong, ...illegal.map((n) => `${n}'s deck isn't legal in this format.`)];
    return { kind, head, lines: lines.length > 3 ? [...lines.slice(0, 2), `And ${lines.length - 2} more.`] : lines };
  }

  const api = { address, wholeAddress, shortAddress, serverName, checkedWords, backs, eventStep, LEN, normalize, pasted, written, heat, whole, clock, tracker, fits, persons, sitting, waitingFor, nextWaiting, seatKind, goBack, goneWords, leaveText, refusal };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else window.Online = api;
})();
