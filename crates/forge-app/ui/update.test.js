"use strict";
// Run by tests/update.rs: node ui/update.test.js
const assert = require("assert");
globalThis.window = {};
require("./update.js");
const { line, running } = window.Update;

assert.strictEqual(line("0.1.1"), "Version 0.1.1 is ready");
assert.strictEqual(line("1.12.0-beta.2"), "Version 1.12.0-beta.2 is ready");
// nothing is ready, or what is said makes no sense: no line
for (const v of [null, undefined, "", "latest", "1.0 <b>", 3]) assert.strictEqual(line(v), "", String(v));
assert.strictEqual(running("0.1.0"), "Version 0.1.0");
assert.strictEqual(running(undefined), "");
console.log("ok");
