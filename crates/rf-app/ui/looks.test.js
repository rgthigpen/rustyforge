"use strict";
// Run by tests/looks.rs: node ui/looks.test.js
const assert = require("assert");
const fs = require("fs");
globalThis.window = { Table: { el: () => ({}), px: (n) => n + "px" } };
require("./mana.js");
require("./looks.js");
require("./order.js");
const { YES, PICKED_IN_ORDER, shape, menuLines, dice, searches, byName, shown } = window.Looks;
const { ENDS, moved, answer } = window.Order;

// ---- the questions, as `view::ask` words them -----------------------------------------------------------------------

const words = (...texts) => texts.map((text, i) => ({ i, text }));
const cards = (...ids) => ids.map((card, i) => ({ i, text: "A card", card, kind: "card" }));
const players = () => [{ i: 0, text: "You", player: 0 }, { i: 1, text: "Ada", player: 1 }];
const numbers = (...ns) => ns.map((n, i) => ({ i, text: String(n), n }));
const ask = (asks, choices, more = {}) => ({ asks, choices, min: 1, max: 1, ...more });
const yesNo = (asks) => ask(asks, words("Yes", "No"));
const chosen = (wanted, choices, more) => ask("Choose", choices, { wanted, ...more });
const mana = (card) => ({ i: card, text: "Add", card, kind: "mana" });
// the cards that are drawn on the table: 1 to 9
const drawn = () => new Set([1, 2, 3, 4, 5, 6, 7, 8, 9]);
const look = (a) => shape(a, drawn);
const two = (choices, more) => ({ min: choices.length, max: choices.length, ...more });
const ordered = (asks) => ask(asks, cards(20, 21), two([0, 1]));

// every kind of question, and the look it gets
const TABLE = {
  Priority: [[ask("Priority", words("Pass"), { priority: true }), "priority"]],
  PayMana: [[ask("PayMana", words("Auto", "Cancel")), "pay"]],
  Convoke: [[ask("Convoke", cards(1, 2), { min: 0, max: 2 }), "table"]],
  Improvise: [[ask("Improvise", cards(1, 2), { min: 0, max: 2 }), "table"]],
  Delve: [[ask("Delve", cards(20, 21), { min: 0, max: 2 }), "spread"]],
  Mulligan: [[yesNo("Mulligan"), "mulligan"]],
  Bottom: [[ask("Bottom", cards(1, 2, 3), { min: 2, max: 2 }), "table"]],
  Mode: [
    [ask("Mode", words("You gain 4 life.", "Draw a card.")), "lines"],
    [ask("Mode", words("You gain 4 life.", "Draw a card."), { max: 2 }), "lines"],
  ],
  X: [[ask("X", numbers(0, 1, 2)), "number"]],
  Extra: [[yesNo("Extra"), "yesno"]],
  Times: [[ask("Times", numbers(0, 1)), "number"]],
  MoreMana: [[ask("MoreMana", numbers(0, 1)), "number"]],
  Exert: [[yesNo("Exert"), "yesno"]],
  Assist: [[ask("Assist", players(), { min: 0 }), "table"]],
  Help: [[ask("Help", numbers(0, 1)), "number"]],
  OneCost: [[ask("OneCost", words("Pay {2}", "Discard a card")), "menu"]],
  RollAgain: [[ask("RollAgain", numbers(3, 5), { min: 0, max: 2 }), "dice"]],
  ChangeRoll: [[ask("ChangeRoll", numbers(3, 5), { min: 0 }), "dice"]],
  Protection: [
    [ask("Protection", words("White", "Blue", "Black", "Red", "Green")), "menu"],
    [ask("Protection", words("Artifacts", "White")), "menu"],
  ],
  Door: [[ask("Door", words("Bottomless Pool", "Locker Room")), "menu"]],
  Splice: [[ask("Splice", cards(1), { min: 0 }), "table"]],
  PayAttack: [[yesNo("PayAttack"), "yesno"]],
  Enlist: [[ask("Enlist", cards(1, 2), { min: 0 }), "table"]],
  OldTarget: [[ask("OldTarget", cards(1, 2)), "table"]],
  NewTarget: [[ask("NewTarget", players(), { min: 0 }), "table"]],
  KeepTargets: [[yesNo("KeepTargets"), "yesno"]],
  Gift: [[ask("Gift", players(), { min: 0 }), "table"]],
  Target: [[ask("Target", cards(1, 2)), "table"]],
  Share: [[ask("Share", numbers(1, 2)), "number"]],
  Attack: [[ask("Attack", cards(1), { min: 0 }), "attack"]],
  Band: [[ask("Band", cards(1, 2), { min: 0, max: 2 }), "table"]],
  Block: [[ask("Block", cards(1), { blocks: [] }), "block"]],
  CombatDamage: [[ask("CombatDamage", numbers(0, 1)), "number"]],
  OrderTriggers: [[ordered("OrderTriggers"), "stack"]],
  OrderCopies: [[ordered("OrderCopies"), "stack"]],
  May: [[yesNo("May"), "yesno"]],
  AbilityCost: [[ask("AbilityCost", words("Pay {1}{G}", "Pay 3 life")), "menu"]],
  Miracle: [[yesNo("Miracle"), "yesno"]],
  PayUnless: [
    [yesNo("PayUnless"), "yesno"],
    // riot
    [ask("PayUnless", words("+1/+1 counter", "Haste"), { wanted: "Either" }), "menu"],
  ],
  PayTrigger: [[yesNo("PayTrigger"), "yesno"]],
  Discard: [[ask("Discard", cards(1, 2), { max: 2 }), "table"]],
  Sacrifice: [[ask("Sacrifice", cards(1, 2)), "table"]],
  Pay: [
    [ask("Pay", words("Exile three cards", "Sacrifice a Food")), "menu"],
    [ask("Pay", cards(1, 2)), "table"],
  ],
  CounterKind: [[ask("CounterKind", words("+1/+1", "Charge")), "menu"]],
  PlayAs: [
    [ask("PlayAs", [{ i: 0, text: "Cast Stomp {1}{R}", card: 20, kind: "cast" }], { min: 0 }), "menu"],
    [ask("PlayAs", [{ i: 0, text: "Cast a spell whose way of being cast takes a long line", card: 20, kind: "cast" }]), "lines"],
  ],
  Find: [[ask("Find", cards(20, 21), { min: 0 }), "spread"]],
  Reveal: [[ask("Reveal", cards(1, 2)), "table"]],
  CardName: [[ask("CardName", words("Opt", "Shock")), "names"]],
  Draft: [[ask("Draft", words("Opt", "Shock")), "names"]],
  OpeningHand: [[ask("OpeningHand", cards(1, 2), { min: 0, max: 2 }), "table"]],
  DrawUpTo: [[ask("DrawUpTo", numbers(0, 1)), "number"]],
  DiscardInstead: [[yesNo("DiscardInstead"), "yesno"]],
  Who: [[ask("Who", players()), "table"]],
  Surveil: [[ask("Surveil", cards(20, 21), { min: 0, max: 2 }), "scry"]],
  ScryBottom: [[ask("ScryBottom", cards(20, 21), { min: 0, max: 2 }), "scry"]],
  ScryTop: [[ordered("ScryTop"), "stack"]],
  AttachTo: [[ask("AttachTo", cards(1, 2)), "table"]],
  Arrange: [[ordered("Arrange"), "stack"]],
  ManaColor: [[ask("ManaColor", words("white", "blue")), "mana"]],
  Choose: [],
  Source: [[ask("Source", cards(1, 2)), "table"]],
  UntapSome: [[ask("UntapSome", cards(1, 2), { min: 0, max: 2 }), "table"]],
  Untap: [[yesNo("Untap"), "yesno"]],
  Shield: [[ask("Shield", numbers(0, 1)), "number"]],
  DamageSource: [[ask("DamageSource", cards(1, 2)), "table"]],
  Replacement: [[ask("Replacement", [{ i: 0, card: 1, kind: "card" }, { i: 1, card: 2, kind: "card" }]), "stack"]],
  Keyword: [[ask("Keyword", words("Flying", "Trample")), "menu"]],
  KeepLegend: [[ask("KeepLegend", cards(1, 2)), "table"]],
};

// every kind of thing an effect asks for
const WANTED = {
  Objects: [[chosen("Objects", cards(1, 2)), "table"]],
  Number: [[chosen("Number", numbers(1, 2)), "number"]],
  Type: [
    [chosen("Type", words("Artifact", "Creature", "Land")), "menu"],
    // where a countered spell goes
    [chosen("Type", words("Top of library", "Exile")), "menu"],
    [chosen("Type", words(..."abcdefgh")), "lines"],
    [chosen("Type", words(..."abcdefghijklm")), "search"],
  ],
  Counter: [[chosen("Counter", words("+1/+1", "Charge")), "menu"]],
  Name: [[chosen("Name", words("Opt", "Shock")), "names"]],
  Colors: [
    [chosen("Colors", words("White", "Blue", "Black", "Red", "Green")), "menu"],
    [chosen("Colors", words("White", "Blue", "Black"), { max: 2, min: 2 }), "colors"],
    // the color of mana that is about to be made
    [chosen("Colors", words("White", "Blue"), { mana: true }), "mana"],
  ],
  Ability: [
    [chosen("Ability", words("Draw a card.", "You lose 1 life.")), "lines"],
    [chosen("Ability", [mana(3), mana(3)]), "mana"],
  ],
  Vote: [
    [chosen("Vote", words("Carnage", "Homage")), "menu"],
    [chosen("Vote", words("Carnage", "Homage"), { min: 0 }), "menu"],
    [chosen("Vote", cards(1, 2)), "table"],
  ],
  Sticker: [
    [chosen("Sticker", words("Flying", "2/2")), "menu"],
    [chosen("Sticker", words("Whenever this creature attacks, you gain 1 life.")), "lines"],
  ],
  Sector: [[chosen("Sector", words("Alpha", "Beta", "Gamma")), "menu"]],
  Either: [
    [chosen("Either", words("Tap", "Untap")), "menu"],
    [chosen("Either", words("Odd", "Even")), "menu"],
    [chosen("Either", words("Heads", "Tails")), "menu"],
    [chosen("Either", words("Left", "Right"), { min: 0 }), "menu"],
    [chosen("Either", [{ i: 0, text: "[A]", pile: ["A"] }, { i: 1, text: "[B]", pile: ["B"] }]), "piles"],
  ],
};

// a kind that the engine gets is not left to chance: it has to be in the tables above
const source = fs.readFileSync(`${__dirname}/../../rf-engine/src/decide.rs`, "utf8");
const variants = (name) => {
  const body = source.split(`pub enum ${name} {`)[1].split("\n}")[0];
  return [...body.matchAll(/^ {4}([A-Z]\w*)/gm)].map((m) => m[1]);
};
assert.deepStrictEqual(Object.keys(TABLE).sort(), variants("Question").sort());
assert.deepStrictEqual(Object.keys(WANTED).sort(), variants("Wanted").sort());
for (const [kind, rows] of [...Object.entries(TABLE), ...Object.entries(WANTED)]) {
  for (const [a, want] of rows) assert.strictEqual(look(a), want, `${kind}: ${JSON.stringify(a)}`);
}
for (const asks of Object.keys(YES)) assert.strictEqual(look(yesNo(asks)), "yesno", asks);

// ---- the limits of the menu ----------------------------------------------------------------------------------------

const keywords = (list, more) => look(ask("Keyword", words(...list), more));
assert.strictEqual(keywords([..."abcdefg"]), "menu");
assert.strictEqual(keywords([..."abcdefgh"]), "lines");
assert.strictEqual(keywords(["x".repeat(40)]), "menu");
assert.strictEqual(keywords(["x".repeat(41)]), "lines");
// a mana symbol is one letter
assert.strictEqual(keywords(["x".repeat(36) + "{2}{W}{W}{U}"]), "menu");
// only one to be picked
assert.strictEqual(keywords(["a", "b"], { max: 2 }), "lines");
assert.strictEqual(look(ask("Protection", words("White", "Blue"), { max: 2 })), "colors");

// colors read as their symbol and their name, other words as they are
const lines = menuLines(ask("Protection", words("White", "Colorless", "Artifacts")));
assert.deepStrictEqual(lines.map((l) => [l.i, l.way]), [[0, "{W} White"], [1, "{C} Colorless"], [2, "Artifacts"]]);
assert.strictEqual(menuLines(chosen("Colors", words("green")))[0].way, "{G} Green");
// a way to play a card is its short words
assert.strictEqual(menuLines(ask("PlayAs", [{ i: 4, text: "Cast Fire // Ice", way: "Fire {1}{R}", card: 2 }]))[0].way, "Fire {1}{R}");

// ---- dice: picked, then confirmed ----------------------------------------------------------------------------------

const change = ask("ChangeRoll", numbers(3, 5), { min: 0 });
assert.deepStrictEqual(dice(change, []), { label: "Change", ready: false, none: "No change" });
assert.deepStrictEqual(dice(change, [1]), { label: "Change", ready: true, none: "No change" });
const again = ask("RollAgain", numbers(3, 5), { min: 0, max: 2 });
assert.deepStrictEqual(dice(again, []), { label: "Reroll", ready: false, none: "Keep them" });
assert.deepStrictEqual(dice(again, [0, 1]), { label: "Reroll 2", ready: true, none: "Keep them" });

// ---- the order that is sent ----------------------------------------------------------------------------------------

// every question whose answer is an order has its window, with words for both ends
assert.deepStrictEqual(Object.keys(ENDS).sort(), ["OrderTriggers", "OrderCopies", "ScryTop", "Arrange", ...PICKED_IN_ORDER].sort());

// the window starts with the order it was given (the engine's, or the one the cards were clicked in), and what is sent
// is what is seen, left to right. What the engine does with each, as the rules code has it:
const names = ["A", "B", "C"];
const sentAfter = (from, to) => answer(moved([0, 1, 2], from, to)).map((i) => names[i]);
// triggers and copies go on the stack first to last: the left one resolves last
assert.deepStrictEqual(ENDS.OrderTriggers.slice(1, 3), ["resolves last", "resolves first"]);
assert.deepStrictEqual(ENDS.OrderCopies.slice(1, 3), ["resolves last", "resolves first"]);
assert.deepStrictEqual(sentAfter(2, 0).reverse(), ["B", "A", "C"]);
// scry (turn.rs, effects/cards.rs): what is kept goes back last card first, so the left one ends on top
assert.deepStrictEqual(ENDS.ScryTop.slice(1, 3), ["Top", "Bottom"]);
const library = [];
for (const c of sentAfter(2, 0).reverse()) library.unshift(c);
assert.deepStrictEqual(library, ["C", "A", "B"]);
// the bottom (turn.rs): one after the other to the bottom, so the right one is the very bottom
assert.deepStrictEqual(ENDS.Bottom.slice(1, 3), ["Top", "Bottom"]);
const under = ["library"];
for (const c of sentAfter(2, 0)) under.push(c);
assert.deepStrictEqual(under, ["library", "C", "A", "B"]);
// the others are used or moved first to last
for (const asks of ["OpeningHand", "Arrange"]) assert.deepStrictEqual(ENDS[asks].slice(1, 3), ["First", "Last"]);

// a search shows the cards of the library by name, not in its order; what is typed narrows it, what is picked stays
const shelf = ["Swamp", "Sol Ring", "Forest", "Solemn Simulacrum", "Forest", "Gemstone Array"].map((name, i) => ({ i, zone: "Library", text: `${name} {2}`, face: { name } }));
const seen = (typed, picks = []) => shown(shelf, typed, picks).map((c) => c.i);
assert.ok(searches({ choices: shelf }) && !searches({ choices: [{ i: 0, zone: "Graveyard" }] }));
assert.deepStrictEqual(byName(shelf).map((c) => c.i), [2, 4, 5, 1, 3, 0]);
assert.deepStrictEqual(shelf.map((c) => c.i), [0, 1, 2, 3, 4, 5]);
assert.deepStrictEqual(seen(""), [2, 4, 5, 1, 3, 0]);
// the names that start with it first
assert.deepStrictEqual(seen(" SO "), [1, 3]);
assert.deepStrictEqual(seen("s"), [1, 3, 0, 2, 4, 5]);
assert.deepStrictEqual(seen("ring", [0, 1]), [1, 0]);
assert.deepStrictEqual(seen("nothing"), []);

console.log("looks: ok");
