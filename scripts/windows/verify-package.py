#!/usr/bin/env python3
"""Windows paketini denetler: dosya listesi, yan ikililerin SHA-256'sı, x64 PE ve DLL içe aktarımları,
yasak OpenH264 ikilisi, indirme adresleri, derleyen kişinin klasör yolları, lisans bildirimleri,
kaynak teklifinin bu sürümü göstermesi.

  python scripts/windows/verify-package.py [--sidecars target/windows-yan] [--self-test] ZIP_YA_DA_KLASÖR

Klasör verilirse kurulum programının kurduğu dizin de denetlenebilir (uninstall.exe beklenir).
--self-test: paketin bozulmuş kopyalarının her biri reddedilmeli.
"""

import argparse
import hashlib
import importlib.util
import json
import pathlib
import re
import shutil
import struct
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("linux_paket", ROOT / "scripts/verify-linux-packages.py")
linux = importlib.util.module_from_spec(spec)
spec.loader.exec_module(linux)

FILES = {"pathfinder.exe", "pf-ffmpeg.exe", "libmp3lame.dll", "license-mit", "license-apache", "source-offer.txt", "licenses"}
NOTICES = {  # licenses/ffmpeg altındaki ad kalıbı -> metinde geçmesi gereken
    "ffmpeg-*-COPYING.LGPLv2.1": "GNU LESSER GENERAL PUBLIC LICENSE",
    "lame-*-COPYING": "GNU LIBRARY GENERAL PUBLIC LICENSE",
    "libvpx-*-LICENSE": "The WebM Project",
    "opus-*-COPYING": "Xiph.Org",
    "dav1d-*-COPYING": "VideoLAN",
    "zlib-*-LICENSE": "Jean-loup Gailly",
    "mingw-w64-common-*-copyright": "winpthreads",
    "gcc-mingw-w64-base-*-copyright": "GCC RUNTIME LIBRARY EXCEPTION",
}
VERSION = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
HOME = re.compile(rb"[A-Za-z]:[\\/]+Users[\\/]+(?!Public\b)[^\\/\x00\"<>|]{1,40}[\\/]|/home/[a-z][a-z0-9_-]*/|/srv/[a-z]", re.I)
# Ayrı kurulum isteyen ya da pakette olmaması gereken kitaplıklar.
BAD_DLL = re.compile(r"^(vcruntime|msvcp|concrt|libgcc|libwinpthread|libstdc|av(codec|format|util)|.*openh264|libx26)", re.I)


class Bad(Exception):
    pass


def need(ok, text: str) -> None:
    if not ok:
        raise Bad(text)


def imports(data: bytes) -> list[str]:
    """x64 PE dosyasının (gecikmeli olanlar dahil) içe aktardığı DLL adları."""
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    need(data[:2] == b"MZ" and data[pe:pe + 4] == b"PE\0\0", "PE değil")
    machine, count = struct.unpack_from("<HH", data, pe + 4)
    need(machine == 0x8664, f"x64 değil: {machine:#x}")
    opt = pe + 24
    table = opt + struct.unpack_from("<H", data, pe + 20)[0]
    sections = [struct.unpack_from("<IIII", data, table + 40 * i + 8) for i in range(count)]

    def at(rva: int) -> int:
        for size, va, raw_size, raw in sections:
            if va <= rva < va + max(size, raw_size):
                return rva - va + raw
        raise Bad(f"geçersiz adres: {rva:#x}")

    names = []
    for entry, step, field in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from("<I", data, opt + 112 + 8 * entry)[0]
        pos = at(rva) if rva else 0
        while pos and (name := struct.unpack_from("<I", data, pos + field)[0]):
            start = at(name)
            names.append(data[start:data.index(b"\0", start)].decode("ascii"))
            pos += step
    return names


def check(root: pathlib.Path, sidecars: pathlib.Path) -> str:
    extra = {p.name.lower() for p in root.iterdir()} ^ FILES
    need(extra <= {"uninstall.exe"}, f"beklenmeyen ya da eksik dosya: {sorted(extra - {'uninstall.exe'})}")

    for line in (sidecars / "SHA256SUMS.txt").read_text().splitlines():
        want, name = line.split(maxsplit=1)
        name = name.lstrip("*")
        need(hashlib.sha256((root / name).read_bytes()).hexdigest() == want, f"SHA-256 uyuşmuyor: {name}")

    for name in ("Pathfinder.exe", "pf-ffmpeg.exe", "libmp3lame.dll"):
        dlls = imports((root / name).read_bytes())
        need(dlls, f"{name}: içe aktarım okunamadı")
        bad = [d for d in dlls if BAD_DLL.match(d)]
        need(not bad, f"{name} ek kitaplık istiyor: {bad}")

    linux.scan_tree_for_cisco("windows", root)
    app = (root / "Pathfinder.exe").read_bytes()
    for m in linux.DOWNLOAD_URL_RX.finditer(app):
        need(app.startswith(linux.CISCO_URL.encode(), m.start()), f"beklenmeyen indirme adresi: {m.group(0)!r}")

    files = [p for p in root.rglob("*") if p.is_file()]
    for p in files:
        data = p.read_bytes()
        need(data, f"boş dosya: {p.name}")
        hits = HOME.findall(data)
        need(not hits, f"{p.name} içinde kişisel klasör yolu ({len(hits)} kez)")
        for name, rx in linux.FORBIDDEN_PRIVACY_PATTERNS:
            need(name == "USER_HOME_PATH" or not rx.search(data), f"{p.name}: {name}")

    offer = (root / "SOURCE-OFFER.txt").read_text(encoding="utf-8")
    versions = set(re.findall(r"(?:/v|pathfinder-|the v)([^\s/]+?)(?=\s|$|-corresponding)", offer))
    need(versions == {VERSION}, f"kaynak teklifi başka sürümü gösteriyor: {sorted(versions)}")

    lic = root / "licenses"
    for pattern, text in NOTICES.items():
        found = list((lic / "ffmpeg").glob(pattern))
        need(found, f"lisans eksik: {pattern}")
        need(text in found[0].read_text(encoding="utf-8", errors="ignore"), f"lisans metni beklenen değil: {found[0].name}")
    conf = set((lic / "ffmpeg/buildconf.txt").read_text(encoding="utf-8").split())
    need({"--disable-network", "--disable-gpl", "--disable-nonfree", "--disable-version3"} <= conf, "buildconf eksik bayrak")
    need(not {"--enable-gpl", "--enable-nonfree", "--enable-version3", "--enable-libopenh264"} & conf, "buildconf yasak bayrak")

    inv = json.loads((lic / "inventory.json").read_text(encoding="utf-8"))
    need(inv["target"] == "x86_64-pc-windows-msvc", f"envanter hedefi: {inv['target']}")
    bundled = [r for r in inv["components"] if r["distribution_class"] in ("static_app_rust", "bundled_frontend")]
    need(len(bundled) > 300, f"envanterde yalnızca {len(bundled)} paket var")
    for rec in bundled:
        need(rec["notice_sha256"], f"bildirimi yok: {rec['name']}")
        for rel, digest in rec["notice_sha256"].items():
            p = lic / rel
            need(p.is_file() and hashlib.sha256(p.read_bytes()).hexdigest() == digest, f"eksik ya da bozuk bildirim: {rel}")
    return f"{len(files)} dosya, {len(bundled)} bildirimli paket"


def self_test(root: pathlib.Path, sidecars: pathlib.Path) -> int:
    def append(name: str, data: bytes):
        def act(d: pathlib.Path) -> None:
            with (d / name).open("ab") as f:
                f.write(data)
        return act

    def remove(pattern: str):
        return lambda d: next(d.glob(pattern)).unlink()

    cases = {
        "yan ikili değişmiş": (append("pf-ffmpeg.exe", b"x"), "SHA-256 uyuşmuyor"),
        "kişisel yol": (append("Pathfinder.exe", b"\0C:\\Users\\deneme\\.cargo\\x.rs\0"), "kişisel klasör yolu"),
        "indirme adresi": (append("Pathfinder.exe", b"\0https://example.org/a/b.exe\0"), "indirme adresi"),
        "OpenH264 kodu": (append("Pathfinder.exe", linux.OPENH264_INTERNAL_MARKERS[0]), "OpenH264"),
        "fazla dosya": (append("vcruntime140.dll", b"MZ"), "beklenmeyen ya da eksik dosya"),
        "MinGW bildirimi yok": (remove("licenses/ffmpeg/mingw-w64-common-*"), "lisans eksik"),
        "Rust bildirimi yok": (remove("licenses/app/notices/*"), "eksik ya da bozuk bildirim"),
        "kaynak teklifi eski": (lambda d: shutil.copy(ROOT / "scripts/windows/SOURCE-OFFER.txt", d), "kaynak teklifi"),
    }
    for name, (act, want) in cases.items():
        with tempfile.TemporaryDirectory(prefix="pf-paket-") as td:
            copy = pathlib.Path(td) / "p"
            shutil.copytree(root, copy)
            act(copy)
            try:
                check(copy, sidecars)
            except (Bad, AssertionError) as e:
                need(want in str(e), f"öz sınama '{name}' başka nedenle reddedildi: {e}")
            else:
                raise Bad(f"öz sınama '{name}' kabul edildi")
    return len(cases)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("package", type=pathlib.Path)
    ap.add_argument("--sidecars", type=pathlib.Path, default=ROOT / "target/windows-yan")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    with tempfile.TemporaryDirectory(prefix="pf-paket-") as td:
        root = a.package
        if root.is_file():
            with zipfile.ZipFile(root) as z:
                z.extractall(td)
            tops = list(pathlib.Path(td).iterdir())
            need(len(tops) == 1 and tops[0].is_dir(), f"ZIP tek klasör içermeli: {[t.name for t in tops]}")
            root = tops[0]
        print("paket uygun:", check(root, a.sidecars))
        if a.self_test:
            print("öz sınama:", self_test(root, a.sidecars), "bozuk kopya reddedildi")
    return 0


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    try:
        sys.exit(main())
    except (Bad, AssertionError) as e:
        print(f"PAKET UYGUN DEĞİL: {e}", file=sys.stderr)
        sys.exit(1)
