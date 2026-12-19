"use strict";
// What the main menu says about versions. No page is needed for it (ui/update.test.js runs it with node).
window.Update = (() => {
  // the version as it is written: digits and dots, with what follows a dash (`0.2.0-beta.1`); anything else is no version
  const valid = (v) => typeof v === "string" && /^\d+(\.\d+)*(-[0-9A-Za-z.]+)?$/.test(v);

  // the line when a newer version was downloaded and waits for a restart; nothing otherwise
  const line = (ready) => (valid(ready) ? `Version ${ready} is ready` : "");

  // the quiet mark of the version that runs
  const running = (version) => (valid(version) ? `Version ${version}` : "");

  return { line, running };
})();
