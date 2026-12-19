// Moves a real mouse over every kind of button on a page, to its middle and its edges, and clicks it: a hover effect must
// not flicker (the word leaving the mouse as it lifts), and the click must reach the button that is under the mouse.
// Serve crates/forge-app (python3 -m http.server 8000) and run, with CHROME naming a Chrome or Chromium:
//   CHROME=... node dev/hover.js "http://127.0.0.1:8000/dev/dev.html?menu&decks=duel"
"use strict";
const { spawn } = require("child_process");
const fs = require("fs"), os = require("os"), path = require("path");

// runs in the page
async function tryAll() {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms)), raf = () => new Promise((r) => requestAnimationFrame(r)); await sleep(4500);
  await sleep(1500);
  const mouse = (k, x, y) => realMouse(JSON.stringify([k, x, y]));
  let got = null; window.addEventListener("click", (e) => { got = e.target.closest("button"); e.stopImmediatePropagation(); e.preventDefault(); }, true);
  const name = (e) => e ? `${[...e.classList].join(".")} "${(e.getAttribute("aria-label") ?? e.textContent).trim().slice(0, 24)}"` : "nothing";
  const bad = [], seen = new Set(); let tried = 0;
  for (const e of document.querySelectorAll("#stage button:not(:disabled), #stage .can:not(.card)")) {
    const r = e.getBoundingClientRect(); if (r.width < 4 || r.bottom > innerHeight || r.right > innerWidth || r.top < 0 || r.left < 0) continue;
    const key = [...e.classList].join(".") + e.parentNode.className; if (seen.has(key) && !e.closest(".dk-corner")) continue; seen.add(key);
    mouse("move", 2, 450); await sleep(140);
    const pts = [[r.left + r.width / 2, r.top + r.height / 2], [r.left + r.width / 2, r.bottom - 1], [r.left + r.width / 2, r.top + 1], [r.left + 1, r.top + r.height / 2], [r.right - 1, r.top + r.height / 2]];
    for (const [i, [x, y]] of pts.entries()) {
      const at = document.elementFromPoint(x, y)?.closest("button, .can"); if (at !== e) { if (i === 0) bad.push(`covered: ${name(e)} by ${name(at)}`); continue; }
      tried++; mouse("move", x, y); await sleep(30); let was = e.matches(":hover"), flips = 0;
      for (let k = 0; k < 14; k++) { await raf(); mouse("move", x + (k % 2) * 0.4, y); const h = e.matches(":hover"); if (h !== was) flips++; was = h; }
      if (flips > 1 || !was) bad.push(`${["centre", "bottom", "top", "left", "right"][i]} of ${name(e)}: ${flips} flips, hovered ${was}`);
      got = null; mouse("down", x, y); await sleep(50); mouse("up", x, y); await sleep(40); if (got !== e && !(got === null && !e.matches("button"))) bad.push(`click at ${["centre", "bottom", "top", "left", "right"][i]} of ${name(e)} went to ${name(got)}`);
    }
  }
  return `${tried} places tried; ` + (bad.length ? bad.slice(0, 14).join("\n  ") : "all good");
}

const url = process.argv[2];
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "hover-"));
const ch = spawn(process.env.CHROME ?? "google-chrome", ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${dir}`, "--window-size=1440,900", "--hide-scrollbars", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const end = (m) => { console.log(m); ch.kill(); setTimeout(() => { fs.rmSync(dir, { recursive: true, force: true }); process.exit(m.endsWith("all good") ? 0 : 1); }, 400); };
setTimeout(() => end("TIMEOUT"), 280000);
let buf = ""; ch.stderr.on("data", async (d) => {
  buf += d; const m = buf.match(/ws:\/\/[^\s]+/); if (!m || ch.started) return; ch.started = true;
  const port = new URL(m[0]).port, t = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((x) => x.type === "page");
  const ws = new WebSocket(t.webSocketDebuggerUrl); let id = 0; const wait = new Map();
  const send = (method, params = {}) => new Promise((r) => { wait.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
  ws.onmessage = (e) => { const x = JSON.parse(e.data); if (x.id) wait.get(x.id)?.(x.result ?? x.error); else if (x.method === "Runtime.bindingCalled") { const [k, X, Y] = JSON.parse(x.params.payload); send("Input.dispatchMouseEvent", { type: k === "down" ? "mousePressed" : k === "up" ? "mouseReleased" : "mouseMoved", x: X, y: Y, button: k === "move" ? "none" : "left", buttons: k === "down" ? 1 : 0, clickCount: k === "move" ? 0 : 1 }); } };
  ws.onopen = async () => {
    await send("Page.enable"); await send("Runtime.enable"); await send("Runtime.addBinding", { name: "realMouse" });
    await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await send("Page.navigate", { url }); await new Promise((r) => setTimeout(r, 800));
    const r = await send("Runtime.evaluate", { expression: `(${tryAll})()`, awaitPromise: true, returnByValue: true });
    end(r.exceptionDetails ? "ERROR " + JSON.stringify(r.exceptionDetails).slice(0, 500) : r.result?.value ?? "no answer: " + JSON.stringify(r).slice(0, 900));
  };
});
