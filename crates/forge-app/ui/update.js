"use strict";
// What the main menu says about versions. No page is needed for it (ui/update.test.js runs it with node).
window.Update = (() => {
  // the version as it is written: digits and dots, with what follows a dash (`0.2.0-beta.1`); anything else is no version
  const valid = (v) => typeof v === "string" && /^\d+(\.\d+)*(-[0-9A-Za-z.]+)?$/.test(v);

  // the line when a newer version was downloaded and waits for a restart; nothing otherwise
  const line = (ready) => (valid(ready) ? `Version ${ready} is ready` : "");

  // the quiet mark of the version that runs
  const running = (version) => (valid(version) ? `Version ${version}` : "");

  // what the look for a newer version is doing (`update_state` from the app): checking, downloading, up to date; nothing
  // when it is off, or when the version is ready (then `line` says so, with its Restart)
  const doing = (s) => {
    switch (s?.state) {
      case "checking": return "checking for updates…";
      case "downloading": {
        if (!valid(s.version)) return "";
        const p = Number.isInteger(s.percent) && s.percent >= 0 && s.percent <= 100 ? ` ${s.percent}%` : "";
        return `downloading ${s.version}…${p}`;
      }
      case "current": return "up to date";
      case "failed": return "could not check for updates";
      default: return "";
    }
  };

  // the corner line: the version that runs, and what the look is doing
  const corner = (version, s) => [running(version), doing(s)].filter(Boolean).join(" · ");

  return { line, running, doing, corner };
})();
