// The skins there are. To add one: put its folder here (skin.css and skin.js, and its fonts if it has any) and add a
// line to LIST (skins that differ only in colour share a script and a style, see `shared` below). The page loads the skin that the settings name (kept in localStorage as well, so that the page knows
// it before the settings have been read), else the first. Nothing else knows the names.
"use strict";

window.Skins = (() => {
  // `look` is what the box in the settings shows of it, before it is loaded
  const LIST = [
    { id: "anvil", name: "Anvil", look: { background: "#2b2f33", color: "#ffe3a0" } },
    { id: "neon", name: "Neon", look: { background: "#120d24", color: "#7df9ff" } },
    // the bare skin, dark and light: what they share is in basic.css and basic.js (`shared`), their folders have the colours
    { id: "basic", name: "Basic dark", look: { background: "#1e2421", color: "#ecebe4", textShadow: "none" }, shared: "basic" },
    { id: "basic-light", name: "Basic light", look: { background: "#dde3dd", color: "#141a16", textShadow: "none" }, shared: "basic" },
    // pixel art: what both share is in pixel.css and pixel.js; each folder says how its table looks (`theme`: it has a
    // skin.js of its own, loaded before the shared one)
    { id: "pixel8", name: "8-bit", look: { background: "#000000", color: "#f8d848" }, shared: "pixel", theme: true },
    { id: "pixel16", name: "16-bit", look: { background: "#242a3c", color: "#f4c860" }, shared: "pixel", theme: true },
  ];
  const KEY = "rustyforge.skin";

  const known = (id) => LIST.some((s) => s.id === id);
  let saved = null;
  try { saved = window.localStorage?.getItem(KEY); } catch (e) { /* no storage: the first skin */ }
  // `?skin=name` in the address tries a skin for this page without remembering it (to look at one, or to take pictures)
  const asked = /[?&]skin=([\w-]+)/.exec(window.location?.search ?? "")?.[1];
  const id = known(asked) ? asked : known(saved) ? saved : LIST[0].id;

  // the skin's files, where this file is. A skin with `shared` has only its colours in its folder (and with `theme`,
  // what its script says of its own): the rest of its style and its script are beside this file, under that name
  const base = document.currentScript.src.replace(/skins\.js(\?.*)?$/, "");
  const { shared, theme } = LIST.find((s) => s.id === id);
  const styles = (shared ? [`${shared}.css`] : []).concat(`${id}/skin.css`);
  const scripts = (!shared || theme ? [`${id}/skin.js`] : []).concat(shared ? `${shared}.js` : []);
  document.write(styles.map((f) => `<link rel="stylesheet" href="${base}${f}">`).join("") + scripts.map((f) => `<script src="${base}${f}"><\/script>`).join(""));

  // the settings say which skin is wanted: when it is not the one that is loaded, remember it and load the page again
  function want(wanted) {
    if (!known(wanted) || wanted === id) return false;
    try { window.localStorage?.setItem(KEY, wanted); } catch (e) { return false; }
    if (asked) window.location.href = window.location.href.replace(/([?&])skin=[\w-]+&?/, "$1").replace(/[?&]$/, "");
    else window.location.reload();
    return true;
  }

  return { list: LIST, id, want };
})();
