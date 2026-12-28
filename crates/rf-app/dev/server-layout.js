// Measures the screens of servers and tournaments in every skin, so that what runs into something else or off the
// stage is found by a number and not by eye. Run by hand, with the page harness served:
//   python3 -m http.server --bind 127.0.0.1 -d crates/rf-app 8797
//   node crates/rf-app/dev/server-layout.js 8797 [--only text] [--skin id] [--shoot dir] [--tab n]
// CHROME names the browser if it is not where macOS keeps it. `--shoot` also writes a picture of each screen;
// `--tab n` presses Tab n times first and says what has the keyboard then.
"use strict";
const { spawn } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const args = process.argv.slice(2);
const flag = (name) => (args.includes(name) ? args[args.indexOf(name) + 1] : null);
const PORT = args[0] ?? "8797";
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const SKINS = flag("--skin") ? [flag("--skin")] : ["anvil", "neon", "basic", "basic-light", "pixel8", "pixel16"];

const menu = (q) => `menu&server=${q}`;
const CASES = [
  "where&friends", "where&friends&many&long", "add", "change&long", "join&long", "joinnew&long", "room", "guest", "setup", "setup&commander",
  "people", "people&long", "people32", "people32&long", "people&commander&long", "lobby&long", "lobby&n=32&long", "hosting&long", "hosting&n=32&long", "hosting&commander&long",
  "round", "round&long&rounds=7&at=2", "round32", "round32&rounds=6&at=5", "round32&long&rounds=7&at=6", "commander", "commander&long&rounds=7", "commanderdone&long", "commanderdone&host&long",
  "timeover", "done", "done&rounds=3", "done&n=32&long", "bye&long", "host", "host&rounds=3", "host&rounds=5", "host&rounds=6", "host&rounds=7",
  "host&n=32&rounds=5", "host&n=32&rounds=6&at=4", "host&n=32&rounds=7", "host&n=32&long&rounds=7&at=7",
  "organiser", "organiser&long&rounds=5", "organiser&n=32&long&rounds=7", "alldone", "alldone&n=32", "end", "end&organise", "end&n=32&long&rounds=7",
].map(menu).concat(["f=four-003-t7-priority&server=away&for=312", "f=two-006-t8-priority&server=away&for=312", "f=two-006-t8-priority&server=turns"]);
// `--only text`: the screens with that in their query; `--only =query`: that one
const only = flag("--only");
const cases = CASES.filter((c) => !only || (only[0] === "=" ? c === only.slice(1) : c.includes(only)));

// runs in the page: every word and billet of the stage as a box, and what is wrong between them
function measure() {
  const stage = document.getElementById("stage"), s = stage.getBoundingClientRect(), k = s.width / 1440;
  const table = !location.search.includes("menu");
  const own = (e) => e.closest('[class*="srv-"], .tour-turns, .away-text');
  const boxes = [], cuts = [];
  const seen = (e) => {
    for (let a = e; a && a !== stage; a = a.parentElement) {
      const c = getComputedStyle(a);
      if (c.display === "none" || c.visibility === "hidden" || +c.opacity === 0) return false;
    }
    return !e.closest(".card, .dk-card, svg");
  };
  const clip = (r, e) => {
    let { left, top, right, bottom } = r;
    for (let a = e; a && a !== stage; a = a.parentElement) {
      if (getComputedStyle(a).overflowX === "visible") continue;
      const b = a.getBoundingClientRect();
      left = Math.max(left, b.left); right = Math.min(right, b.right); top = Math.max(top, b.top); bottom = Math.min(bottom, b.bottom);
    }
    return { left, top, right, bottom };
  };
  const add = (r, e, what, inset) => {
    const dy = (r.bottom - r.top) * inset;
    const b = { x: (r.left - s.left) / k, y: (r.top + dy - s.top) / k, x2: (r.right - s.left) / k, y2: (r.bottom - dy - s.top) / k, e, what };
    if (b.x2 - b.x > 1 && b.y2 - b.y > 1) boxes.push(b);
  };
  const walk = document.createTreeWalker(stage, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    const e = n.parentElement;
    if (!n.textContent.trim() || !seen(e)) continue;
    const range = document.createRange();
    range.selectNodeContents(n);
    for (const r of range.getClientRects()) add(clip(r, e), e.closest("button") ?? e, n.textContent.trim(), 0.2);
    // (a server's address is shown whole only in part, on purpose)
    if (!e.closest(".srv-long") && getComputedStyle(e).textOverflow === "ellipsis" && range.getBoundingClientRect().width > e.getBoundingClientRect().width + 0.3) cuts.push(n.textContent.trim());
  }
  for (const b of stage.querySelectorAll("button.billet, button.act, input")) if (seen(b) && getComputedStyle(b).color !== "rgba(0, 0, 0, 0)") add(b.getBoundingClientRect(), b, `[${b.textContent.trim() || b.getAttribute("aria-label")}]`, 0.08);
  const out = [];
  // a word wider than the billet it is on
  for (const b of stage.querySelectorAll("button.billet")) {
    if (!seen(b) || !b.querySelector("span")) continue;
    const range = document.createRange();
    range.selectNodeContents(b.querySelector("span"));
    const inner = range.getBoundingClientRect(), outer = b.getBoundingClientRect();
    if (inner.left < outer.left - 2 || inner.right > outer.right + 2) out.push(`spills: ${b.textContent.trim()} by ${Math.round((inner.width - outer.width) / k)}`);
  }
  const say = (b) => `${b.what.slice(0, 30)} @${Math.round(b.x)},${Math.round(b.y)}-${Math.round(b.x2)},${Math.round(b.y2)}`;
  boxes.forEach((a, i) => {
    if (table && !own(a.e)) return;
    if (a.x < -1 || a.y < -1 || a.x2 > 1434 || a.y2 > 901) out.push(`off the stage: ${say(a)}`);
    boxes.forEach((b, j) => {
      if (i === j || (!table && j < i) || a.e === b.e || a.e.contains(b.e) || b.e.contains(a.e)) return;
      const w = Math.min(a.x2, b.x2) - Math.max(a.x, b.x), h = Math.min(a.y2, b.y2) - Math.max(a.y, b.y);
      if (h <= 1) return;
      if (w > 1) out.push(`overlap: ${say(a)} | ${say(b)}`);
      else if (-w < 8 && h > 0.4 * Math.min(a.y2 - a.y, b.y2 - b.y)) out.push(`touch (${Math.round(-w)}): ${say(a)} | ${say(b)}`);
    });
  });
  for (const c of cuts) out.push(`cut: ${c.slice(0, 60)}`);
  return out;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// one tab of the browser, spoken to by its own socket
async function tab(debug) {
  const made = await (await fetch(`http://127.0.0.1:${debug}/json/new?about:blank`, { method: "PUT" })).json();
  const ws = new WebSocket(made.webSocketDebuggerUrl);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
  const waiting = new Map(), errors = [];
  let id = 0;
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.method === "Runtime.exceptionThrown") errors.push(d.params.exceptionDetails.exception?.description ?? d.params.exceptionDetails.text);
    waiting.get(d.id)?.(d);
  };
  const call = (method, params = {}) => new Promise((ok, no) => {
    waiting.set((id += 1), (d) => (d.error ? no(new Error(d.error.message)) : ok(d.result)));
    ws.send(JSON.stringify({ id, method, params }));
  });
  await call("Runtime.enable");
  await call("Page.enable");
  await call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await call("Emulation.setFocusEmulationEnabled", { enabled: true });
  const run = async (text) => (await call("Runtime.evaluate", { expression: text, awaitPromise: true, returnByValue: true })).result.value;
  return { call, run, errors };
}

(async () => {
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), "rf-layout-"));
  const chrome = spawn(CHROME, ["--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run", "--disable-background-timer-throttling", "--disable-renderer-backgrounding", `--user-data-dir=${profile}`, "--remote-debugging-port=0", "about:blank"], { stdio: "ignore" });
  let found = 0;
  try {
    const portFile = path.join(profile, "DevToolsActivePort");
    for (let i = 0; i < 100 && !fs.existsSync(portFile); i += 1) await sleep(100);
    const debug = fs.readFileSync(portFile, "utf8").split("\n")[0];
    const jobs = SKINS.flatMap((skin) => cases.map((c) => ({ skin, c })));
    let next = 0;
    const work = async () => {
      const t = await tab(debug);
      for (let job = jobs[next++]; job; job = jobs[next++]) {
        t.errors.length = 0;
        await t.call("Page.navigate", { url: `http://127.0.0.1:${PORT}/dev/dev.html?${job.c}&skin=${job.skin}` });
        // drawn, its fonts loaded, and no longer changing
        await sleep(1800);
        await t.run("document.fonts.ready.then(() => 0)");
        await sleep(400);
        for (let i = 0; i < +(flag("--tab") ?? 0); i += 1) {
          for (const type of ["keyDown", "keyUp"]) await t.call("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
        }
        if (flag("--tab")) {
          await sleep(500);
          console.log(`${job.skin} ${job.c}: ${await t.run('(document.activeElement.getAttribute("aria-label") || document.activeElement.textContent).trim()')}`);
        }
        const wrong = [...(await t.run(`(${measure})()`)), ...t.errors.map((e) => `error: ${e.split("\n")[0]}`)];
        found += wrong.length;
        if (wrong.length) console.log(`== ${job.skin} ${job.c}\n  ${wrong.join("\n  ")}`);
        if (flag("--shoot")) {
          const dir = path.join(flag("--shoot"), job.skin);
          fs.mkdirSync(dir, { recursive: true });
          const { data } = await t.call("Page.captureScreenshot", { format: "png" });
          fs.writeFileSync(path.join(dir, `${job.c.replace(/^menu&server=/, "").replace(/[^\w-]+/g, "_")}.png`), Buffer.from(data, "base64"));
        }
      }
    };
    await Promise.all([work(), work(), work(), work()]);
    console.log(`${jobs.length} screens, ${found} findings`);
  } finally {
    chrome.kill();
    await new Promise((r) => chrome.on("exit", r));
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
  }
})();
