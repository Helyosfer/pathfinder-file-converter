#!/usr/bin/env python3
"""Hazır şekil ve eğri yazı tanımlarını (ECMA-376) sıkı bir metne çevirir.

    python3 -I scripts/gen-presets.py presetShapeDefinitions.xml > crates/pf-office/src/drawing/presets.txt
    python3 -I scripts/gen-presets.py presetTextWarpDefinitions.xml > crates/pf-office/src/drawing/warps.txt

Kaynak: ECMA-376 Part 1, OfficeOpenXML-DrawingMLGeometries. ECMA standartları herkese koşulsuz
açıktır (ECMA tüzüğü 9.4). Şekillerin kopyası Apache POI 5.5.1'dendir; oradaki iki bilinen yanlış
(`upArrow`, `upDownArrow`) düzeltilmiştir. Eğri yazılarınki docx4j 17.3.0'dakiyle aynıdır. İkisinin de
bildirimi paketlere girer (`scripts/gen-licenses.py`, `OFFICE_TABLES`).

Satır: ad|ayarlar|formüller|yazı alanı|yol|yol…
  ayar     ad=değer;…
  formül   ad=işlem a b c;…
  yol      [w=…,h=…,f=dolgu,s=0]:M x y L x y Q x y x y C x y x y x y A wR hR başlangıç süpürme Z
"""

import sys
from xml.etree import ElementTree

FILLS = {"none": "n", "darken": "D", "darkenLess": "d", "lighten": "L", "lightenLess": "l"}
STEPS = {"moveTo": "M", "lnTo": "L", "quadBezTo": "Q", "cubicBezTo": "C"}


def local(node):
    return node.tag.split("}")[-1]


def child(node, name):
    return next((c for c in node if local(c) == name), None)


def guides(node):
    return ";".join(
        f"{g.get('name')}={' '.join(g.get('fmla').split()).removeprefix('val ')}"
        for g in (node if node is not None else [])
    )


def path(p):
    head = [f"{k}={p.get(k)}" for k in ("w", "h") if p.get(k)]
    if p.get("fill") in FILLS:
        head.append("f=" + FILLS[p.get("fill")])
    if p.get("stroke") in ("0", "false"):
        head.append("s=0")
    out = []
    for step in p:
        kind = local(step)
        if kind == "close":
            out.append("Z")
        elif kind == "arcTo":
            out.append("A " + " ".join(step.get(k) for k in ("wR", "hR", "stAng", "swAng")))
        else:
            out.append(STEPS[kind] + " " + " ".join(f"{q.get('x')} {q.get('y')}" for q in step))
    return ",".join(head) + ":" + " ".join(out)


def main():
    root = ElementTree.parse(sys.argv[1]).getroot()
    for shape in root:
        rect = child(shape, "rect")
        area = " ".join(rect.get(k) for k in "ltrb") if rect is not None else "l t r b"
        fields = [local(shape), guides(child(shape, "avLst")), guides(child(shape, "gdLst")), area]
        fields += [path(p) for p in child(shape, "pathLst")]
        line = "|".join(fields)
        assert "\n" not in line and line.count("|") == len(fields) - 1, local(shape)
        print(line)


if __name__ == "__main__":
    main()
