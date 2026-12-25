#!/usr/bin/env python3
"""Pathfinder Narrow Sans: Liberation Sans 2.1.5'in (SIL OFL 1.1) yatayda daraltılmış hâli.

    python3 scripts/fonts/make-narrow.py        (fontTools ister; yalnız yazı tipini yenilerken)

Arial Narrow'un harf genişliği Arial'inkinin 0,82 katıdır. Liberation Sans Narrow kullanılmaz:
1.07 sürümü GPL türevi bir lisansla gelir. "Liberation" OFL'nin saklı adıdır, bu yüzden ad
değişir; "Narrow" sonda değildir, çünkü dizgi motoru (Typst) aile adının sonundaki genişlik
sözcüğünü atar.
"""
import pathlib

from fontTools import subset
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

FONTS = pathlib.Path(__file__).resolve().parents[2] / "crates/pf-office/fonts"
RATIO = 0.82
# Arial Narrow'da daraltılmayan işaretler.
FULL = {0x00B0, 0x00B1, 0x00F7, *range(0x2190, 0x2196)}
KEEP = [
    *range(0x20, 0x7F), *range(0xA0, 0x250), *range(0x2C6, 0x2DE), *range(0x300, 0x370),
    *range(0x370, 0x530), *range(0x1E00, 0x1F00), *range(0x2010, 0x2070), *range(0x2070, 0x20D0),
    *range(0x2100, 0x2200), 0x2202, 0x2206, 0x220F, 0x2211, 0x2212, 0x2215, 0x2219, 0x221A, 0x221E,
    0x221F, 0x2229, 0x222B, 0x2248, *range(0x2260, 0x2266), 0x2302, 0x2310, 0x2320, 0x2321,
    *range(0x2500, 0x2670), 0xFB01, 0xFB02,
]


def values(obj, seen):
    """GPOS ağacındaki yatay değerler (ValueRecord, Anchor)."""
    if id(obj) in seen:
        return
    seen.add(id(obj))
    if isinstance(obj, (list, tuple)):
        for o in obj:
            values(o, seen)
        return
    if isinstance(obj, dict):
        for o in obj.values():
            values(o, seen)
        return
    if not hasattr(obj, "__dict__"):
        return
    for k, v in vars(obj).items():
        if k in ("XAdvance", "XPlacement", "XCoordinate") and isinstance(v, int):
            setattr(obj, k, round(v * RATIO))
        else:
            values(v, seen)


for style in ("Regular", "Bold", "Italic", "BoldItalic"):
    font = TTFont(FONTS / f"LiberationSans-{style}.ttf", recalcTimestamp=False)
    options = subset.Options()
    options.hinting = False
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.notdef_outline = True
    options.drop_tables += ["FFTM", "kern", "gasp"]
    s = subset.Subsetter(options)
    s.populate(unicodes=KEEP)
    s.subset(font)

    full = {g for c, g in font.getBestCmap().items() if c in FULL}
    glyphs, width = font.getGlyphSet(), {}
    drawn = {}
    for name in font.getGlyphOrder():
        x = 1.0 if name in full else RATIO
        advance = font["hmtx"][name][0]
        width[name] = advance if name in full else round(advance * RATIO)
        rec, pen = DecomposingRecordingPen(glyphs), TTGlyphPen(None)
        glyphs[name].draw(rec)
        rec.replay(TransformPen(pen, (x, 0, 0, 1, 0, 0)))
        drawn[name] = pen.glyph(dropImpliedOnCurves=False)
    for name, g in drawn.items():
        font["glyf"][name] = g
        g.recalcBounds(font["glyf"])
        font["hmtx"][name] = (width[name], getattr(g, "xMin", 0) or 0)
    if "GPOS" in font:
        values(font["GPOS"].table, set())

    # Satır yüksekliği Arial Narrow'unki.
    font["hhea"].ascent, font["hhea"].descent, font["hhea"].lineGap = 1916, -434, 0
    os2 = font["OS/2"]
    os2.usWinAscent, os2.usWinDescent = 1888, 434
    os2.usWidthClass = 3
    os2.xAvgCharWidth = round(os2.xAvgCharWidth * RATIO)

    family, shown = "Pathfinder Narrow Sans", {"BoldItalic": "Bold Italic"}.get(style, style)
    names = {
        1: family, 2: shown, 3: f"{family} {shown} 1.0", 4: f"{family} {shown}".replace(" Regular", ""),
        5: "Version 1.0; derived from Liberation Sans 2.1.5", 6: f"PathfinderNarrowSans-{style}",
    }
    table = font["name"]
    table.names = [n for n in table.names if n.platformID == 3 and n.langID == 0x409 and n.nameID in (0, 13, 14)]
    for i, text in names.items():
        table.setName(text, i, 3, 1, 0x409)
    font.save(FONTS / f"PathfinderNarrowSans-{style}.ttf")
