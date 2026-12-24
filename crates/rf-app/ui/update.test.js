"use strict";
// Run by tests/update.rs: node ui/update.test.js
const assert = require("assert");
globalThis.window = {};
require("./update.js");
const { line, running, doing, corner } = window.Update;

assert.strictEqual(line("0.1.1"), "Version 0.1.1 is ready");
assert.strictEqual(line("1.12.0-beta.2"), "Version 1.12.0-beta.2 is ready");
// nothing is ready, or what is said makes no sense: no line
for (const v of [null, undefined, "", "latest", "1.0 <b>", 3]) assert.strictEqual(line(v), "", String(v));
assert.strictEqual(running("0.1.0"), "Version 0.1.0");
assert.strictEqual(running(undefined), "");
// what the look for a newer version is doing, in the corner beside the version that runs
assert.strictEqual(doing({ state: "checking" }), "checking for updates…");
assert.strictEqual(doing({ state: "downloading", version: "0.1.4", percent: 40 }), "downloading 0.1.4… 40%");
assert.strictEqual(doing({ state: "downloading", version: "0.1.4", percent: null }), "downloading 0.1.4…");
assert.strictEqual(doing({ state: "downloading", version: "<b>", percent: 40 }), "");
assert.strictEqual(doing({ state: "current" }), "up to date");
assert.strictEqual(doing({ state: "failed" }), "could not check for updates");
for (const s of [{ state: "off" }, { state: "ready", version: "0.1.4" }, null, undefined, {}]) assert.strictEqual(doing(s), "", JSON.stringify(s));
assert.strictEqual(corner("0.1.3", { state: "checking" }), "Version 0.1.3 · checking for updates…");
assert.strictEqual(corner("0.1.3", { state: "off" }), "Version 0.1.3");
assert.strictEqual(corner(undefined, { state: "current" }), "up to date");
console.log("ok");
