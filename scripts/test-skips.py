#!/usr/bin/env python3
"""Koşullu testlerin özeti: `cargo test` sırasında `PF_SKIP_LEDGER` dizinine yazılan atlama defterini okur.

Testlerdeki `atlandi!` makrosu her atlamada bir satır yazar (sekmeyle ayrılmış): değişken, tür (`tam`: test
gövdesi hiç çalışmadı; `kismi`: testin bir bölümü çalıştı, adı geçen alt beklenti çalışmadı), test adı ve
çalışmayan alt beklenti. Özet satır değil **test adı** sayar; aynı testin birden çok atlaması tek test sayılır.

Kullanım: scripts/test-skips.py DEFTER_DIZINI [--expect DEĞİŞKEN ...]
  --expect V: V ortamda tanımlı değilse defterde V için en az bir atlama olmalı (yoksa koşullu bir test
  sessizce "geçti" görünmüş olabilir); V tanımlıysa V için hiç atlama olmamalı.
"""
import argparse
import collections
import os
import pathlib
import sys


def read(ledger):
    """Defter satırları. Biçimi bozuk satır (ör. iki iş parçacığının karışmış yazısı) hatadır: sayım
    güvenilmez olurdu."""
    import re
    rows, bad = set(), []
    for f in sorted(pathlib.Path(ledger).glob("*.tsv")):
        for line in f.read_text(encoding="utf-8", errors="replace").splitlines():
            parts = line.split("\t")
            if (len(parts) == 4 and re.fullmatch(r"PF_TEST_[A-Z0-9_]+", parts[0])
                    and parts[1] in ("tam", "kismi") and parts[2]):
                rows.add(tuple(parts))
            else:
                bad.append(line)
    if bad:
        for b in bad[:5]:
            print(f"HATA: bozuk defter satırı: {b!r}", file=sys.stderr)
        sys.exit(1)
    return rows


def summarize(rows):
    by_var = collections.defaultdict(lambda: collections.defaultdict(lambda: {"tur": set(), "ne": []}))
    for var, kind, test, what in sorted(rows):
        t = by_var[var][test]
        t["tur"].add(kind)
        if what not in t["ne"]:
            t["ne"].append(what)
    return by_var


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("ledger")
    ap.add_argument("--expect", action="append", default=[])
    a = ap.parse_args()
    by_var = summarize(read(a.ledger))
    bad = []
    for var in sorted(set(by_var) | set(a.expect)):
        tests = by_var.get(var, {})
        full = sum(1 for t in tests.values() if "tam" in t["tur"])
        print(f"KOŞULLU TESTLER ({var} yok): {len(tests)} test atlandı ya da kısmen çalıştı "
              f"({full} tam, {len(tests) - full} kısmi)")
        for name, t in sorted(tests.items()):
            kind = "tam" if "tam" in t["tur"] else "kısmi"
            print(f"  - {name} [{kind}]: " + "; ".join(t["ne"]))
        if var in a.expect:
            set_ = bool(os.environ.get(var))
            if not set_ and not tests:
                bad.append(f"{var} tanımsız ama hiçbir atlama kaydedilmedi (sessiz atlama?)")
            if set_ and tests:
                bad.append(f"{var} tanımlı ama {len(tests)} test yine atladı")
    if bad:
        for b in bad:
            print("HATA: " + b, file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
