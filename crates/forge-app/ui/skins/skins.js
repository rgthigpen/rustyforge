// The skins there are. To add one: put its folder here (skin.css and skin.js, and its fonts if it has any) and add a
// line to LIST. The page loads the skin that the settings name (kept in localStorage as well, so that the page knows
// it before the settings have been read), else the first. Nothing else knows the names.
"use strict";

window.Skins = (() => {
  // `look` is what the box in the settings shows of it, before it is loaded
  const LIST = [
    { id: "anvil", name: "Anvil", look: { background: "#2b2f33", color: "#ffe3a0" } },
    { id: "neon", name: "Neon", look: { background: "#120d24", color: "#7df9ff" } },
  ];
  const KEY = "rustyforge.skin";

  const known = (id) => LIST.some((s) => s.id === id);
  let saved = null;
  try { saved = window.localStorage?.getItem(KEY); } catch (e) { /* no storage: the first skin */ }
  // `?skin=name` in the address tries a skin for this page without remembering it (to look at one, or to take pictures)
  const asked = /[?&]skin=([\w-]+)/.exec(window.location?.search ?? "")?.[1];
  const id = known(asked) ? asked : known(saved) ? saved : LIST[0].id;

  // the skin's files, where this file is
  const base = document.currentScript.src.replace(/skins\.js(\?.*)?$/, "");
  document.write(`<link rel="stylesheet" href="${base}${id}/skin.css"><script src="${base}${id}/skin.js"><\/script>`);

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
