"use strict";
// Run by tests/skins.rs: node ui/skins.test.js
// Every folder in ui/skins is a skin, and every skin must give the UI all that it asks of one: the custom properties
// that the layout and the other skin files use, the members of `window.Skin` that the layout calls. The layout files
// (ui/*.js and ui/*.css) have no colour, shadow, filter or font of their own and draw no pictures.
const assert = require("assert");
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ui = __dirname;
const skinsDir = path.join(ui, "skins");
const read = (f) => fs.readFileSync(f, "utf8");
const layout = fs.readdirSync(ui).filter((f) => /\.(js|css)$/.test(f) && !/\.test\.js$/.test(f)).map((f) => path.join(ui, f));
const folders = fs.readdirSync(skinsDir).filter((f) => fs.statSync(path.join(skinsDir, f)).isDirectory()).sort();
const errors = [];
const fail = (msg) => errors.push(msg);
const rel = (f) => path.relative(ui, f);

// comments say what a thing is: they are not looked at (a line that is only a comment, and /* */)
const code = (text) => text.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " ")).split("\n").map((l) => (/^\s*\/\//.test(l) ? "" : l)).join("\n");

// ---- the list ---------------------------------------------------------------------------------------------------

function loadList(saved) {
  const written = [];
  const store = {};
  const window = { localStorage: { getItem: () => saved ?? null, setItem: (k, v) => { store[k] = v; } }, location: { reload() { store.reloaded = true; } } };
  const document = { currentScript: { src: "file:///app/skins/skins.js" }, write: (html) => written.push(html) };
  vm.runInNewContext(read(path.join(skinsDir, "skins.js")), { window, document });
  return { Skins: window.Skins, written, store };
}
{
  const { Skins, written, store } = loadList(null);
  const ids = Skins.list.map((s) => s.id);
  if (JSON.stringify([...ids].sort()) !== JSON.stringify(folders)) fail(`skins/skins.js lists ${ids.join(", ")}, the folders of ui/skins are ${folders.join(", ")}`);
  for (const s of Skins.list) {
    if (!s.name || typeof s.look?.background !== "string" || typeof s.look?.color !== "string") fail(`skins.js: ${s.id} has no name, or no look.background and look.color for its box in the settings`);
  }
  assert.strictEqual(Skins.id, ids[0], "without a saved choice the first skin is loaded");
  assert.ok(written.join("").includes(`skins/${ids[0]}/skin.css`) && written.join("").includes(`skins/${ids[0]}/skin.js`), "the page loads the skin's css and js");
  assert.strictEqual(Skins.want("no-such-skin"), false, "a skin that is not listed is not wanted");
  assert.strictEqual(Skins.want(Skins.id), false, "the skin that is loaded is not loaded again");
  for (const id of ids.slice(1)) {
    assert.strictEqual(loadList(id).Skins.id, id, "the saved skin is the one that is loaded");
    assert.strictEqual(Skins.want(id), true);
    assert.strictEqual(store["rustyforge.skin"], id);
  }
  assert.strictEqual(loadList("no-such-skin").Skins.id, ids[0], "a saved skin that is not listed falls back to the first");
}
for (const page of ["index.html", "../dev/dev.html"]) {
  const html = read(path.join(ui, page));
  if (!html.includes("skins/skins.js")) fail(`${page} does not load skins/skins.js`);
  if (/skins\/[a-z0-9-]+\/skin\./i.test(html)) fail(`${page} names a skin; only skins/skins.js knows them`);
}

// ---- what the layout uses of a skin -----------------------------------------------------------------------------

const skinFiles = (id) => ["skin.css", "skin.js"].map((f) => path.join(skinsDir, id, f));
const texts = new Map();
for (const f of [...layout, ...folders.flatMap(skinFiles)]) {
  if (!fs.existsSync(f)) { fail(`${rel(f)} is missing`); continue; }
  texts.set(f, code(read(f)));
}
const layoutTexts = layout.map((f) => [f, texts.get(f)]);

// custom properties: used (var(--x)) anywhere; those that the layout or the page itself sets are not the skin's
const used = new Set();
for (const t of texts.values()) for (const m of t.matchAll(/var\(\s*(--[\w-]+)/g)) used.add(m[1]);
// names that are built at run time (`var(--pip-${c})`): the whole set that they can take
const DYNAMIC = { "--pip-": "WUBRGC", "--frame-": "WUBRGMAL" };
for (const name of [...used]) {
  if (!name.endsWith("-")) continue;
  used.delete(name);
  if (!DYNAMIC[name]) fail(`${name}\${…} is built at run time: say which names it can be in DYNAMIC in skins.test.js`);
  else for (const c of DYNAMIC[name]) used.add(name + c);
}
const runtime = new Set();
for (const [, t] of layoutTexts) {
  for (const m of t.matchAll(/setProperty\(\s*["'`](--[\w-]+)/g)) runtime.add(m[1]);
  for (const m of t.matchAll(/(--[\w-]+)\s*:/g)) runtime.add(m[1]);
}
const jsOfSkin = (id) => texts.get(path.join(skinsDir, id, "skin.js")) ?? "";
for (const m of Object.values([...texts.entries()].filter(([f]) => f.includes(`${path.sep}skins${path.sep}`) && f.endsWith(".js")))) for (const x of m[1].matchAll(/setProperty\(\s*["'`](--[\w-]+)/g)) runtime.add(x[1]);

for (const id of folders) {
  const css = texts.get(path.join(skinsDir, id, "skin.css")) ?? "";
  const defined = new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]));
  const missing = [...used].filter((n) => !defined.has(n) && !runtime.has(n)).sort();
  if (missing.length) fail(`skins/${id}/skin.css does not define ${missing.join(" ")}`);
  for (const m of css.matchAll(/url\(\s*["']?([^)"']+)/g)) {
    if (!/^(data:|https?:)/.test(m[1]) && !fs.existsSync(path.join(skinsDir, id, m[1]))) fail(`skins/${id}/skin.css: ${m[1]} is not there`);
  }
}
for (const [f, t] of layoutTexts.filter(([f]) => f.endsWith(".css"))) {
  for (const m of t.matchAll(/url\(\s*["']?([^)"']+)/g)) if (!/^(data:|https?:)/.test(m[1]) && !fs.existsSync(path.join(ui, m[1]))) fail(`${rel(f)}: ${m[1]} is not there`);
}

// members of window.Skin: called anywhere in the layout, there in every skin
const wanted = new Set();
for (const [, t] of layoutTexts) for (const m of t.matchAll(/\bSkin\.(\w+)/g)) wanted.add(m[1]);
const fakeDocument = { createElement: () => ({ getContext: () => ({ measureText: (s) => ({ width: String(s).length * 10 }) }) }) };
// what to call a member with, to see that it draws: [arguments], by name
const SAMPLES = {
  fit: [["Start", 40]], billet: [[], [100, 50]], arrow: [[[0, 0], [20, 10], [300, 200], 11, "hot"], [[0, 0], [20, 10], [300, 200], 11, "steel"]],
  glass: [[26, "x", "left:1px"], [34]], ember: [["left:0px"]], next: [["left:0px"]], foil: [["ABC"], [null]], pack: [["#334455"]], avatar: [[40]], handle: [[true], [false]], deckView: [[true], [false]], crown: [[true], [false]],
};
const SLAB = { crack: [[0, 500], [700, 470], [1440, 520]], forks: [[[300, 480], [320, 300]]], plates: [{ pts: [[0, 0], [400, 0], [300, 480]], shade: 0.2 }], glows: [{ pts: [[0, 500], [300, 490]], w: 40, o: 0.5 }], warm: [[0, 500], [300, 490]], hot: [[0, 500], [200, 495]], white: [[0, 500], [100, 498]], sparks: [[100, 497, 3, true]] };
const TABLE = () => ({ W: 1440, H: 900, crack: [[0, 450], [700, 430], [1440, 470]], crackY: () => 450, forks: [{ pts: [[300, 440], [320, 300]], active: true }], plates: [{ pts: [[0, 0], [400, 0], [300, 440]], active: true }, { pts: [[400, 0], [900, 0], [700, 430]] }], warm: 400, hot: 300 });
const draws = (v) => (typeof v === "string" && v.includes("<")) || (v && typeof v === "object" && ("base" in v || "over" in v));

for (const id of folders) {
  const window = {};
  try {
    vm.runInNewContext(read(path.join(skinsDir, id, "skin.js")), { window, document: fakeDocument, Math, Array, Object, String, Number, JSON });
  } catch (e) { fail(`skins/${id}/skin.js does not load: ${e.message}`); continue; }
  const skin = window.Skin;
  if (!skin) { fail(`skins/${id}/skin.js does not set window.Skin`); continue; }
  if (skin.name !== id) fail(`skins/${id}/skin.js: Skin.name is ${JSON.stringify(skin.name)}, not ${JSON.stringify(id)}`);
  // the shape of the lines that part the screen: declared, and what the layout asks of it works
  const L = skin.lines;
  if (!L || !["cracked", "straight"].includes(L.shape)) fail(`skins/${id}/skin.js: Skin.lines.shape is ${JSON.stringify(L?.shape)}, not "cracked" or "straight"`);
  else {
    const css = texts.get(path.join(skinsDir, id, "skin.css")) ?? "";
    const lean = Number(/--lean\s*:\s*([\d.]+)/.exec(css)?.[1]);
    if (L.lean !== lean) fail(`skins/${id}: Skin.lines.lean is ${L.lean} but --lean in skin.css is ${lean}`);
    const [c0, slope] = L.crack(400, 0.1, 1000);
    if (L.shape === "straight" && !(slope === 0 && L.jag(7) === 0 && L.lean === 0)) fail(`skins/${id}: a straight skin has no slope, no jag and no lean`);
    if (L.shape === "straight" && c0 !== 350) fail(`skins/${id}: a straight line is level at the middle of the slanted one (${c0}, not 350)`);
    if (L.shape === "cracked" && !(c0 === 400 && slope === 0.1 && L.jag(7) === 7 && L.lean === 1)) fail(`skins/${id}: a cracked line keeps its slope and jag`);
    const ys = new Set(L.flat([[0, 5], [10, 9]]).map((q) => q[1]));
    if (L.shape === "straight" && ys.size !== 1) fail(`skins/${id}: Skin.lines.flat does not make a point list level`);
  }
  const missing = [...wanted].filter((k) => !(k in skin)).sort();
  if (missing.length) fail(`skins/${id}/skin.js: window.Skin has no ${missing.join(" ")}`);
  // the members that can be tried here are, with the arguments that the layout gives them
  const tries = { ...SAMPLES, table: [[TABLE()]], slab: [[], [SLAB], [{ ...SLAB, part: "glow" }]] };
  for (const [k, argLists] of Object.entries(tries)) {
    if (typeof skin[k] !== "function") continue;
    for (const args of argLists) {
      try {
        const r = skin[k](...args);
        if (k === "fit" ? !(r.w > 0 && r.h > 0) : k === "foil" ? typeof r !== "string" : !draws(r)) fail(`skins/${id}/skin.js: Skin.${k}(${args.map((a) => JSON.stringify(a)).join(", ").slice(0, 40)}) draws nothing`);
      } catch (e) { fail(`skins/${id}/skin.js: Skin.${k} throws: ${e.message}`); }
    }
  }
  for (const k of ["eye", "hourglass"]) if (k in skin && !String(skin[k]).includes("<svg")) fail(`skins/${id}/skin.js: Skin.${k} is not a picture`);
}

// ---- what the layout does not have ------------------------------------------------------------------------------

// nothing is allowed that is not named here: [file, text that may appear in a line that matches]
const ALLOWED = [];
const NAMED = "black|white|red|green|blue|yellow|orange|purple|pink|brown|gray|grey|silver|gold|navy|teal|cyan|magenta|maroon|crimson|tan|ivory";
const RULES = [
  ["a colour", /#[0-9a-fA-F]{3,8}\b|\b(?:rgba?|hsla?|hwb|oklch|oklab)\(/],
  ["a named colour", new RegExp(`\\b(?:color|background(?:-color)?|border(?:-\\w+)*-color|outline-color|fill|stroke|stop-color)["']?\\s*[:=]\\s*["'\`]?(?:${NAMED})\\b`, "i")],
  ["a shadow", /(?:box-shadow|text-shadow|boxShadow|textShadow)["']?[ \t]*[:=][ \t]*(?![ \t]|["'`]?var\()|drop-shadow\(/],
  ["a filter", /(?:^|[\s;{"'`,])(?:-webkit-)?(?:backdrop-)?filter["']?[ \t]*[:=][ \t]*(?![ \t]|["'`]?var\()/m],
  ["a font family", (line, css) => {
    const m = line.match(/(?:font-family|fontFamily)["']?[ \t]*[:=][ \t]*([^;}]*)/);
    if (!m) return false;
    // what is left of the value when the variables and the mana font are taken out
    const rest = m[1].replace(/["'`]?var\([^)]*\)["'`]?|["'`]?Mana["'`]?/g, "");
    return css ? /[a-z]/i.test(rest) : /["'`]/.test(rest);
  }],
  ["a font shorthand with a family", (line) => {
    const m = line.match(/(?:^|[\s;{"'`,])font["']?[ \t]*[:=][ \t]*["'`]?([^;"'`}]*)/);
    return !!m && /[a-z]/i.test(m[1].replace(/var\([^)]*\)|inherit|\b(?:normal|bold|italic|oblique)\b|[\d.]+(?:px|em|rem|%)?/g, ""));
  }],
  ["a picture (an inline drawing is the skin's)", /<(?:path|circle|rect|ellipse|line|polygon|polyline|filter|defs|linearGradient|radialGradient|g|use|image)\b|\b(?:stroke|fill|stop-color)=/],
];
for (const [f, t] of layoutTexts) {
  t.split("\n").forEach((line, i) => {
    for (const [what, re] of RULES) {
      if (!(typeof re === "function" ? re(line, f.endsWith(".css")) : re.test(line))) continue;
      if (ALLOWED.some(([file, text]) => file === rel(f) && line.includes(text))) continue;
      fail(`${rel(f)}:${i + 1} has ${what}, which belongs to the skin: ${line.trim().slice(0, 110)}`);
    }
  });
}

assert.strictEqual(errors.length, 0, "\n" + errors.join("\n"));
console.log(`skins: ${folders.join(", ")} ok`);
