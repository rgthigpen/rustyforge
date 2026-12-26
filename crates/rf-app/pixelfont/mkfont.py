# Makes the two symbol fonts from symbols.py, into the pixel skins. From a venv with fontTools and brotli:  python mkfont.py
# Every `#` is a square of 100 units; runs in a row are one rectangle. The em is the box of the drawing, so a font size
# of N*k puts each square on k screen pixels (N is 9 for 8-bit, 13 for 16-bit).
import os
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from symbols import S

def build(n, pick, name, out):
    em = n * 100
    glyphs, cmap = {".notdef": TTGlyphPen(None).glyph()}, {}
    for label, entry in S.items():
        cp, rows = entry[0], entry[pick]
        assert len(rows) == n and all(len(r) == n for r in rows), (label, n, rows)
        pen = TTGlyphPen(None)
        for j, row in enumerate(rows):
            i = 0
            while i < n:
                if row[i] != "#":
                    i += 1
                    continue
                k = i
                while k < n and row[k] == "#":
                    k += 1
                x0, x1, y0, y1 = i * 100, k * 100, (n - 1 - j) * 100, (n - j) * 100
                pen.moveTo((x0, y0)); pen.lineTo((x0, y1)); pen.lineTo((x1, y1)); pen.lineTo((x1, y0)); pen.closePath()
                i = k
        g = f"uni{cp:04X}"
        glyphs[g] = pen.glyph()
        cmap[cp] = g
    fb = FontBuilder(em, isTTF=True)
    order = list(glyphs)
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    fb.setupHorizontalMetrics({g: (em, getattr(glyphs[g], "xMin", 0)) for g in order})
    fb.setupHorizontalHeader(ascent=em, descent=0)
    fb.setupNameTable({"familyName": name, "styleName": "Regular"})
    fb.setupOS2(sTypoAscender=em, sTypoDescender=0, sTypoLineGap=0, usWinAscent=em, usWinDescent=0)
    fb.setupPost()
    fb.font.flavor = "woff2"
    fb.font.save(out)
    ranges, cps = [], sorted(cmap)
    for c in cps:
        if ranges and ranges[-1][1] == c - 1:
            ranges[-1][1] = c
        else:
            ranges.append([c, c])
    print(name, len(cmap), "glyphs, unicode-range:", ", ".join(f"U+{a:X}" if a == b else f"U+{a:X}-{b:X}" for a, b in ranges))

here = os.path.dirname(os.path.abspath(__file__))
build(9, 1, "Pixel Mana 8", os.path.join(here, "..", "ui", "skins", "pixel8", "fonts", "mana8.woff2"))
build(13, 2, "Pixel Mana 16", os.path.join(here, "..", "ui", "skins", "pixel16", "fonts", "mana16.woff2"))
