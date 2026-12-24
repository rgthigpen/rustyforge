// The picture of a player: the art of a card, round, with the ring that the skin draws round it (`Skin.avatar`). Only
// the name of the card is kept and travels; each window gets the art from Scryfall itself (the app's `a|` pictures). A
// picture that has not come leaves the circle empty, and nothing waits for it.
"use strict";

window.Avatar = (() => {
  // the card of each player at the table, by the name the table shows
  let byName = {};
  // how a picture key becomes an address (the window's `ui.picture`)
  let address = (key) => key;

  // an avatar of `size` pixels at x, y; the picture comes when it comes. With no card `empty` still draws the ring.
  function node(card, size, x, y, empty = false) {
    if (!card && !empty) return null;
    const e = document.createElement("div");
    e.className = "avatar";
    Object.assign(e.style, { left: `${x}px`, top: `${y}px`, width: `${size}px`, height: `${size}px` });
    if (card) {
      const pic = document.createElement("div");
      pic.className = "avatar-pic";
      const img = document.createElement("img");
      img.alt = "";
      img.draggable = false;
      img.onerror = () => img.remove();
      img.src = address(`a|${card}|`);
      pic.append(img);
      e.append(pic);
    }
    const ring = document.createElement("div");
    ring.className = "avatar-ring";
    ring.innerHTML = window.Skin.avatar(size);
    e.append(ring);
    return e;
  }

  return {
    node,
    picture: (f) => { address = f; },
    // who has which card; the players that are not here have none
    names: (map) => { byName = { ...map }; },
    of: (name) => byName[name] ?? "",
  };
})();
