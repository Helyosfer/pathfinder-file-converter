#!/usr/bin/env python3
"""Windows'un bölge ayarlarından Rust tablolarını üretir:
crates/pf-office/src/region/table.rs ve crates/pf-office/src/xlsx/numfmt/names/more.rs.

Kullanım: gen-regions.py <bolge.jsonl>

Girdi bir Windows bilgisayarında aşağıdaki betikle okunur (hiçbir ayarı değiştirmez; kullanıcının kendi
değişiklikleri alınmaz, 0x80000000). Son üretim: Windows 11 26300, 2026-12-25.

  Add-Type -TypeDefinition 'using System; using System.Text; using System.Runtime.InteropServices;
  public static class Nls { [DllImport("kernel32.dll", CharSet=CharSet.Unicode)]
  static extern int GetLocaleInfoEx(string name, uint type, StringBuilder data, int size);
  public static string Get(string name, uint type) { var b = new StringBuilder(512);
  return GetLocaleInfoEx(name, type | 0x80000000u, b, b.Capacity) > 0 ? b.ToString() : ""; } }'
  $t=[ordered]@{sshort=0x1F;slong=0x20;stime=0x1003;dec=0x0E;thou=0x0F;list=0x0C;cur=0x14;icur=0x1B;ineg=0x1C;
  paper=0x100A;grp=0x10;am=0x28;pm=0x29;lcid=0x01}
  foreach($c in [Globalization.CultureInfo]::GetCultures('SpecificCultures')){ $n=$c.Name; $o=[ordered]@{ad=$n}
  foreach($k in $t.Keys){$o[$k]=[Nls]::Get($n,[uint32]$t[$k])}
  $o.ay=@(0..11|%{[Nls]::Get($n,[uint32](0x38+$_))}); $o.ayg=@(0..11|%{[Nls]::Get($n,[uint32](0x10000038+$_))})
  $o.ayk=@(0..11|%{[Nls]::Get($n,[uint32](0x44+$_))}); $o.gun=@(0..6|%{[Nls]::Get($n,[uint32](0x2A+$_))})
  $o.gunk=@(0..6|%{[Nls]::Get($n,[uint32](0x31+$_))}); $o | ConvertTo-Json -Compress }
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "crates/pf-office/src"

# Her dilin ilk bölgesi, tabloda olmayan bölgelerinin de örneğidir (`de-XX` → `de-DE`).
LANGUAGES = """
en-001 af-ZA ar-EG az-Latn-AZ be-BY bg-BG bn-BD bs-Latn-BA ca-ES cs-CZ cy-GB da-DK de-DE el-GR es-ES et-EE eu-ES
fa-IR fi-FI fil-PH fr-FR ga-IE gl-ES gu-IN he-IL hi-IN hr-HR hu-HU hy-AM id-ID is-IS it-IT ja-JP ka-GE kk-KZ km-KH
kn-IN ko-KR ky-KG lb-LU lo-LA lt-LT lv-LV mk-MK ml-IN mn-MN mr-IN ms-MY mt-MT my-MM nb-NO ne-NP nl-NL nn-NO pa-IN
pl-PL ps-AF pt-BR ro-RO ru-RU si-LK sk-SK sl-SI sq-AL sr-Cyrl-RS sv-SE sw-KE ta-IN te-IN tg-Cyrl-TJ th-TH tk-TM
uk-UA ur-PK uz-Latn-UZ vi-VN zh-CN zu-ZA
""".split()

# `names.rs`te elle yazılmış, gerçek çıktılarla denenmiş diller.
KNOWN = {0x09, 0x1F, 0x07, 0x0C, 0x0A, 0x10, 0x16, 0x13, 0x1D, 0x06, 0x14, 0x15, 0x05, 0x19}
# Japonca, Çince ve Korece Excel `mmm` ve `ddd` için İngilizce ad yazar.
ENGLISH = {"ja", "zh", "ko"}


def clean(s: str) -> str:
    # Dar boşluk her yazı tipinde yok; Windows 10'da da olağan bölünmez boşluktur. Yön işaretleri ve
    # sıfır genişlikli boşluk görünmez.
    return re.sub("[\u200b\u200e\u200f\u061c\u2066-\u2069]", "", s).replace("\u202f", "\u00a0")


def code(picture: str, time: bool = False) -> str:
    """Windows'un tarih ya da saat kalıbı (`dddd, d' de 'MMMM`) → Excel biçimi (`dddd, d" de "mmmm`)."""
    out, quoted, i = "", "", 0

    def flush():
        nonlocal out, quoted
        if quoted:
            out += quoted if re.fullmatch(r"[ .,/:-]*", quoted) else f'"{quoted}"'
        quoted = ""

    # `gg` çağın adıdır (Laosça MS); Excel'in böyle bir harfi yoktur.
    s = clean(picture).replace("\u00a0", " ").replace("gg ", "")
    while i < len(s):
        c = s[i]
        if c == "'":
            end = s.find("'", i + 1)
            end = len(s) if end < 0 else end
            quoted += s[i + 1 : end]
            i = end + 1
            continue
        run = len(s) - len(s[i:].lstrip(c)) - i if c in ("dMy", "Hhmst")[time] else 0
        if run:
            flush()
            out += "AM/PM" if c == "t" else c.lower() * run
            i += run
        else:
            quoted += c
            i += 1
    flush()
    return out


def date_mark(r: dict) -> str:
    m = re.search(r"[dmy] ?([./-])", code(r["sshort"]))
    return m.group(1) if m else "-"


def text(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)


def char(s: str) -> str:
    return "'\\''" if s == "'" else f"'{s}'" if s != "\u00a0" else "'\\u{a0}'"


def region(r: dict) -> str:
    short = code(r["sshort"])
    dec = "." if r["dec"] == "/" else r["dec"]
    group = clean(r["thou"]).replace("،", ",")
    names = (r["am"] or "AM", r["pm"] or "PM")
    fields = [
        f"name: {text(r['ad'])}",
        f"lcid: {lcid(r):#06x}",
        f"names: {KEYS[r['ad']]:#06x}",
        f"marks: ({char(dec)}, {char(group)})",
        f"list: {char(r['list'][0] if r['list'][0] in ',;' else ';')}",
        f"date: {char(date_mark(r))}",
        f"short: {text(short)}",
        # Uzak Doğu'da günün adı kendi yazısıyladır; Excel'de onun harfi `a`dır.
        f"long: {text(code(r['slong']).replace('dddd', 'aaaa') if lang(r['ad']) in ENGLISH else code(r['slong']))}",
        f"time: {text(code(r['stime'], True))}",
        f"currency: ({text(clean(r['cur']) or '¤')}, {r['icur']}, {r['ineg']})",
        f"halves: ({', '.join(text(clean(n)) for n in names)})",
        f"letter: {'true' if r['paper'] == '1' else 'false'}",
        f"lakh: {'true' if r['grp'] == '3;2;0' else 'false'}",
    ]
    return "    Region { " + ", ".join(fields) + " },\n"


def lcid(r: dict) -> int:
    """Windows'un numarası; yeni bölgelerin yoktur (0x1000)."""
    n = int(r["lcid"], 16)
    return 0 if n == 0x1000 else n


def words(r: dict) -> tuple[str, ...]:
    """Bölgenin ay ve gün adları; büyük harf ve kısaltma noktası fark sayılmaz."""
    # Yeni Windows İspanyolcanın çoğunda "sept" der; 2026 tarihli gerçek Excel çıktılarında "sep" yazıyor.
    months = [] if lang(r["ad"]) == "es" else r["ayk"]
    short = [n.rstrip(".") for n in months + r["gunk"]]
    return tuple(n.lower() for n in r["ay"] + r["ayg"] + r["gun"] + short)


def names(r: dict, key: int) -> str:
    join = lambda v: text(clean("|".join(v)))
    week = lambda v: v[6:] + v[:6]
    with_day = "" if r["ayg"] == r["ay"] else "|".join(r["ayg"])
    return (
        f"    Names {{ lang: {key:#06x}, date: None, with_day: {text(clean(with_day))},\n"
        f"        months: {join(r['ay'])},\n        short: {join(r['ayk'])},\n"
        f"        days: {join(week(r['gun']))},\n        short_days: {join(week(r['gunk']))} }},\n"
    )


rows = {}
for line in Path(sys.argv[1]).read_text(encoding="utf-8-sig").splitlines():
    if line.strip():
        row = json.loads(line)
        rows[row["ad"]] = row
lang = lambda n: n.split("-")[0]
# Ay ve gün adlarının anahtarı. Dilin ana bölgesinde dilin numarası; aynı numarayı paylaşan dillerde
# (Boşnakça, Hırvatça, Sırpça; iki Norveççe) ve adları ana bölgeden ayrılan ülkelerde (Avusturya'nın `Jänner`i,
# Suriye'nin ayları, Yeni Zelanda'nın `Sept`i) bölgenin kendi numarası. `names.rs`te eski Windows'un kısa adları
# duran dillerde de öyle: Excel onları yalnız biçimde dil yazılıysa basar (`Region::names_of`).
SHARED = {"bs", "hr", "sr", "nn", "cs", "nb", "pl"}
# Adları `names.rs`teki tabloyla aynı olan bölge, dilin ana bölgesi değilse.
MAIN = {"en-001": "en-US", "es-ES": "es-AR"}
KEYS, MORE = {}, []
for first in LANGUAGES:
    main = rows[MAIN.get(first, first)]
    primary = lcid(main) & 0x3FF
    key = lcid(main) if lang(first) in SHARED else primary
    if lang(first) in ENGLISH:
        key = 0x09
    elif key not in KNOWN:
        MORE.append((main, key))
    others = {}
    for n in sorted((n for n in rows if lang(n) == lang(first)), key=lambda n: (lcid(rows[n]) == 0, n)):
        r = rows[n]
        same = lang(first) in ENGLISH or words(r) == words(main)
        if not same and words(r) not in others:
            others[words(r)] = lcid(r) or 0x10000 + len(MORE)
            MORE.append((r, others[words(r)]))
        KEYS[n] = key if same else others[words(r)]

order = []
for first in LANGUAGES:
    order += [first] + sorted(n for n in rows if lang(n) == lang(first) and n not in (first, "en-US"))
head = "// scripts/gen-regions.py üretir; elle değiştirmeyin.\n\n"
(ROOT / "region").mkdir(exist_ok=True)
(ROOT / "region/table.rs").write_text(
    head + "use super::Region;\n\n#[rustfmt::skip]\npub(super) static REGIONS: &[Region] = &[\n"
    + "".join(region(rows[n]) for n in order) + "];\n", encoding="utf-8")
(ROOT / "xlsx/numfmt/names").mkdir(exist_ok=True)
(ROOT / "xlsx/numfmt/names/more.rs").write_text(
    head + "use super::Names;\n\n#[rustfmt::skip]\npub(super) static MORE: &[Names] = &[\n"
    + "".join(names(r, key) for r, key in MORE) + "];\n", encoding="utf-8")
keys = [k for _, k in MORE]
assert len(keys) == len(set(keys)) and not KNOWN & set(keys)
print(len(order), "bölge,", len({lang(r["ad"]) for r, _ in MORE}), "dil daha,", len(MORE), "ad takımı")
