"use strict";
// Which look each kind of question gets: one kind, one look. Nothing here needs a page: `app.js` draws them.
//
//   priority pay attack block notice   on the table, with buttons of their own
//   mana menu                          lines next to the card that asks
//   colors                             mana symbols in the corner: two or more colors
//   yesno mulligan                     two buttons in the corner
//   number dice                        a stepper, or dice that are picked and then confirmed
//   table                              cards, players and spells clicked where they are (or a word in the corner)
//   lines search names spread scry piles   over the darkened table
//   (cards searched for in a library are spread by name; many of them have a box to type in)
//   stack                              the window that orders, or picks the replacement that applies first (order.js)
window.Looks = (() => {
  // the buttons of a question that is yes or no: the molten one is the first choice, the underlined one the second
  const YES = {
    Exert: () => ["Exert", "Don't exert"],
    PayAttack: (a) => [a.cost ? `Pay ${a.cost}` : "Pay", "Don't pay"],
    May: () => ["Yes", "No"],
    PayUnless: (a) => [a.cost ?? "Pay", "Don't pay"],
    PayTrigger: () => ["Pay", "Don't pay"],
    Miracle: () => ["Reveal", "Don't"],
    Untap: () => ["Untap", "Leave it"],
    KeepTargets: () => ["Keep", "New targets"],
    DiscardInstead: () => ["Just one", "No"],
    Extra: (a) => [a.extra ?? "Pay", "Without"],
  };

  // the colors as the engine names them
  const COLOR = { white: "W", blue: "U", black: "B", red: "R", green: "G", colorless: "C" };
  // questions about the order of all their choices, asked in the window
  const ORDERED = ["OrderTriggers", "OrderCopies", "ScryTop", "Arrange"];
  // cards that are picked on the table and, if they are several, then put in order in the window
  const PICKED_IN_ORDER = ["Bottom", "OpeningHand"];
  // what is asked next to the card that asks, if one is to be picked from a few short lines: the questions, and what an
  // effect's "choose" is about. An effect's `Ability` is one of several sentences, and stays on the dark screen
  const MENU = ["Protection", "Keyword", "CounterKind", "OneCost", "AbilityCost", "Pay", "PlayAs", "Door"];
  const MENU_WANTED = ["Colors", "Counter", "Either", "Type", "Vote", "Sector", "Sticker"];
  // as long as a menu gets
  const MOST_LINES = 7, MOST_LETTERS = 40;

  const colorOf = (text) => COLOR[String(text).toLowerCase()];
  const isWords = (cs) => cs.every((c) => c.card == null && c.player == null && c.item == null);
  // a mana symbol takes the room of a letter
  const letters = (way) => way.replace(/\{[^}]*\}/g, "●").length;

  // the lines of the menu: a color reads as its symbol and its name
  const menuLines = (a) =>
    a.choices.map((c) => {
      const text = c.way ?? c.text;
      const symbol = colorOf(text);
      return { i: c.i, way: symbol ? `{${symbol}} ${text[0].toUpperCase()}${text.slice(1)}` : text, title: c.text };
    });

  function inMenu(a) {
    // `wanted` also comes with a question that is one of two things but not an effect's "choose", as riot's
    const kind = a.wanted ? MENU_WANTED.includes(a.wanted) : MENU.includes(a.asks);
    // a card to play is named by the choices themselves; everything else in a menu is words
    if (!kind || a.max !== 1 || (a.asks !== "PlayAs" && !isWords(a.choices))) return false;
    return a.choices.length <= MOST_LINES && menuLines(a).every((l) => letters(l.way) <= MOST_LETTERS);
  }

  // what kind of answer a question wants, which says how it is answered; `drawn` gives the cards drawn on the table
  function shape(a, drawn) {
    if (!a) return null;
    if (a.notice) return "notice";
    if (a.priority) return "priority";
    if (a.asks === "PayMana") return "pay";
    if (a.asks === "Attack") return "attack";
    if (a.asks === "Block" && a.blocks) return "block";
    const cs = a.choices, n = cs.length;
    if (!n) return "none";
    const yesNo = n === 2 && cs[0].text === "Yes" && cs[1].text === "No";
    if (a.asks === "Mulligan" && yesNo) return "mulligan";
    if (YES[a.asks] && yesNo) return "yesno";
    if (a.wanted === "Either" && n === 2 && cs.every((c) => c.pile)) return "piles";
    if (a.asks === "RollAgain" || a.asks === "ChangeRoll") return "dice";
    if (cs.every((c) => typeof c.n === "number") && a.min === 1 && a.max === 1) return "number";
    const words = isWords(cs);
    // which mana to make, under whatever name it is asked: the kind, the color of a mana ability that chooses one first,
    // or the mana ability of one land that an effect has its player use
    if (words && (a.asks === "ManaColor" || (a.mana && a.max === 1)) && cs.every((c) => window.Mana.isKind(c.text))) return "mana";
    if (a.wanted === "Ability" && cs.every((c) => c.kind === "mana" && c.card === cs[0].card)) return "mana";
    if (inMenu(a)) return "menu";
    if (words && (a.wanted === "Colors" || (a.asks === "Protection" && cs.every((c) => colorOf(c.text))))) return "colors";
    if (words && (a.asks === "Draft" || a.asks === "CardName" || a.wanted === "Name")) return "names";
    if (words) return n > 12 ? "search" : "lines";
    if (a.asks === "PlayAs") return "lines";
    if (a.asks === "Surveil" || a.asks === "ScryBottom") return "scry";
    // orders are dragged, and replacements picked, in a window of their own
    if ((ORDERED.includes(a.asks) && a.min === n && n > 1) || (a.asks === "Replacement" && n > 1)) return "stack";
    const table = drawn();
    const away = (c) => c.kind === "trigger" || (c.card != null && !table.has(c.card));
    if (cs.some(away)) return "spread";
    return "table";
  }

  // the buttons under the dice: the molten one once a die is picked, and the way to leave them as they are
  function dice(a, picks) {
    const again = a.asks === "RollAgain", k = picks.length;
    return { label: again && k ? `Reroll ${k}` : again ? "Reroll" : "Change", ready: k > 0, none: again ? "Keep them" : "No change" };
  }

  // cards searched for in a library lie by name, not in the order of the library
  const searches = (a) => a.choices.some((c) => c.zone === "Library");
  const nameOf = (c) => c.face?.name ?? c.text ?? "";
  const byName = (choices) => choices.slice().sort((a, b) => nameOf(a).localeCompare(nameOf(b)) || a.i - b.i);

  // the choices that fit what is typed, those that start with it first
  function found(list, typed, text = nameOf) {
    const q = typed.trim().toLowerCase();
    if (!q) return list;
    const starts = [], has = [];
    for (const c of list) {
      const t = text(c).toLowerCase();
      if (t.startsWith(q)) starts.push(c);
      else if (t.includes(q)) has.push(c);
    }
    return [...starts, ...has];
  }

  // the cards of a search to show: those that fit, and after them those that are picked, which stay in sight
  function shown(choices, typed, picks) {
    const list = found(byName(choices), typed);
    return [...list, ...byName(choices).filter((c) => picks.includes(c.i) && !list.includes(c))];
  }

  return { YES, COLOR, PICKED_IN_ORDER, shape, menuLines, dice, searches, byName, found, shown };
})();
