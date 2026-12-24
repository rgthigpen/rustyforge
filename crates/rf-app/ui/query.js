// A search in Scryfall's syntax as pieces the panel can find and rewrite: the panel's marks write terms into the
// query and light up from what is typed. The search itself is the app's (src/search.rs); this only edits the text.
"use strict";

window.Query = (() => {
  // every key the app reads, by its short name
  const KEYS = {
    c: "c", color: "c", colors: "c", colour: "c", id: "id", identity: "id", ci: "id", t: "t", type: "t", o: "o", oracle: "o",
    fo: "o", fulloracle: "o", mv: "mv", cmc: "mv", manavalue: "mv", pow: "pow", power: "pow", tou: "tou", toughness: "tou",
    loy: "loy", loyalty: "loy", r: "r", rarity: "r", s: "s", set: "s", e: "s", edition: "s", f: "f", format: "f", legal: "f",
    banned: "banned", restricted: "restricted", is: "is", not: "not", k: "k", kw: "k", keyword: "k", a: "a", artist: "a",
    year: "year", m: "m", mana: "m", order: "order", name: "name",
  };
  const CWORD = { white: "w", blue: "u", black: "b", red: "r", green: "g", colorless: "c", azorius: "wu", dimir: "ub", rakdos: "br", gruul: "rg",
    selesnya: "gw", orzhov: "wb", izzet: "ur", golgari: "bg", boros: "rw", simic: "gu", bant: "gwu", esper: "wub", grixis: "ubr", jund: "brg",
    naya: "rgw", abzan: "wbg", jeskai: "urw", sultai: "bgu", mardu: "rwb", temur: "gur" };
  const unq = (v) => v.replace(/^"(.*)"$/, "$1");

  // split where Scryfall splits: brackets, "or", a "-" before brackets; quoted words and /regex/ values whole
  function tokens(q) {
    const out = [];
    let i = 0;
    while (i < q.length) {
      const ch = q[i];
      if (/\s/.test(ch)) { i += 1; continue; }
      if (ch === "(" || ch === ")") { out.push(ch); i += 1; continue; }
      if (ch === "-" && q[i + 1] === "(") { out.push("NOT"); i += 1; continue; }
      let j = i, quote = false;
      while (j < q.length) {
        const c = q[j];
        if (c === '"') quote = !quote;
        else if (!quote && c === "/" && j > i && /[:=<>]/.test(q[j - 1])) {
          j += 1;
          while (j < q.length && q[j] !== "/") j += q[j] === "\\" ? 2 : 1;
        } else if (!quote && /[\s()]/.test(c)) break;
        j += 1;
      }
      const w = q.slice(i, Math.min(j, q.length));
      out.push(w.toLowerCase() === "or" ? "OR" : w);
      i = j;
    }
    return out;
  }

  // one word as a term: key, comparison, value
  function termOf(w) {
    let neg = false;
    if (w[0] === "-" && w.length > 1) { neg = true; w = w.slice(1); }
    const m = w.match(/^([a-z]+)(:|!=|<=|>=|=|<|>)(.*)$/i);
    let t;
    if (m && KEYS[m[1].toLowerCase()]) {
      const val = unq(m[3]);
      t = { k: KEYS[m[1].toLowerCase()], op: m[2], v: /^\/.+\/$/.test(val) ? val : val.toLowerCase(), raw: w };
    } else if (m) t = { k: "bad", v: w, raw: w };
    else if (w[0] === "!") t = { k: "exact", v: unq(w.slice(1)).toLowerCase(), raw: w };
    else t = { k: "name", v: unq(w).toLowerCase(), raw: w };
    return neg ? { ...t, neg: true } : t;
  }

  // the query's top-level pieces: a bracketed group is one piece
  function pieces(q) {
    const out = [];
    const low = (t) => (t === "OR" ? "or" : t);
    let cur = [], depth = 0, neg = "";
    tokens(q).forEach((t) => {
      if (t === "NOT" && !depth) { neg = "-"; return; }
      if (t === "NOT") { cur.push("-"); return; }
      if (t === "(") depth += 1;
      if (depth) cur.push(low(t)); else { out.push(neg + low(t)); neg = ""; }
      if (t === ")") {
        depth -= 1;
        if (!depth) { out.push(neg + cur.join(" ").replace(/\( /g, "(").replace(/ \)/g, ")").replace(/- \(/g, "-(")); cur = []; neg = ""; }
      }
    });
    if (cur.length) out.push(neg + cur.join(" "));
    return out.filter((p) => p !== ")");
  }

  // a piece the panel may rewrite: not negated, not bracketed, not next to "or"
  const plain = (P, i) => P[i - 1] !== "or" && P[i + 1] !== "or" && P[i][0] !== "-" && P[i][0] !== "(" && P[i] !== "or";
  const findTerm = (P, keys, pred) => P.findIndex((w, i) => {
    if (!plain(P, i)) return false;
    const t = termOf(w);
    return keys.includes(t.k) && (!pred || pred(t));
  });
  // puts `text` where the term is (or at the end), or takes the term out when `text` is empty
  function rewrite(q, keys, text, pred) {
    const P = pieces(q), i = findTerm(P, keys, pred);
    if (i >= 0) { if (text) P[i] = text; else P.splice(i, 1); } else if (text) P.push(text);
    return P.join(" ");
  }
  function termIn(q, keys, pred) {
    const P = pieces(q), i = findTerm(P, keys, pred);
    return i >= 0 ? termOf(P[i]) : null;
  }
  const letters = (v) => CWORD[v] ?? v;

  return { tokens, termOf, pieces, rewrite, termIn, letters };
})();
