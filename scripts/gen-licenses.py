#!/usr/bin/env python3
"""Pathfinder için gerçek dağıtım içeriğine dayalı üçüncü taraf lisans envanterini,
THIRD_PARTY_LICENSES.md belgesini ve paketlere girecek özgün telif/lisans/NOTICE
metinlerini deterministik olarak üretir ve denetler.

Kullanım:
  python3 scripts/gen-licenses.py --write                      # THIRD_PARTY_LICENSES.md üretir
  python3 scripts/gen-licenses.py --check                      # tazelik + politika denetimi (CI)
  python3 scripts/gen-licenses.py --collect-notices <dizin>    # özgün metinleri + inventory.json toplar
"""

import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD_PARTY_LICENSES.md"
VERSION = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]
SOURCE_ARCHIVE = f"pathfinder-{VERSION}-corresponding-source.tar.gz"
PUBLIC_REPO = "https://github.com/Helyosfer/pathfinder-file-converter"
TARGET_TRIPLE = os.environ.get("PF_LICENSE_TARGET") or "x86_64-unknown-linux-gnu"
WINDOWS = "windows" in TARGET_TRIPLE
SYSTEM = "Windows" if WINDOWS else "Linux"

# İzin verilen ana uygulama (statik Rust + gömülü arayüz) lisans atomları.
PERMISSIVE_AND_ALLOWED = {
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unlicense",
    "BSL-1.0",
    "CC0-1.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "IJG",
    "OFL-1.1",
    "MPL-2.0",
    "CDLA-Permissive-2.0",
    "bzip2-1.0.6",
    "OpenSSL",
    "NCSA",
    "MIT-0",
}

PREFERENCE_ORDER = [
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unlicense",
    "CC0-1.0",
    "BSL-1.0",
    "Unicode-3.0",
    "IJG",
    "OFL-1.1",
    "MPL-2.0",
    "CDLA-Permissive-2.0",
]

SIDE_LICENSES = {
    "ffmpeg": ("LGPL-2.1-or-later", "https://ffmpeg.org/legal.html"),
    "openh264": ("BSD-2-Clause", "https://github.com/cisco/openh264/blob/master/LICENSE"),
    "libvpx": ("BSD-3-Clause + PATENTS", "https://chromium.googlesource.com/webm/libvpx/+/refs/heads/main/LICENSE"),
    "opus": ("BSD-3-Clause", "https://opus-codec.org/license/"),
    "dav1d": ("BSD-2-Clause", "https://code.videolan.org/videolan/dav1d/-/blob/master/COPYING"),
    "lame": ("LGPL-2.0-or-later", "https://lame.sourceforge.io/"),
    "zlib": ("Zlib", "https://zlib.net/zlib_license.html"),
    "libdrm": ("MIT", "https://gitlab.freedesktop.org/mesa/drm"),
    "libva": ("MIT", "https://github.com/intel/libva/blob/master/COPYING"),
    "vkheaders": ("Apache-2.0 OR MIT", "https://github.com/KhronosGroup/Vulkan-Headers/blob/main/LICENSE.md"),
    "nvheaders": ("MIT", "https://github.com/FFmpeg/nv-codec-headers"),
}

# İsteğe bağlı OpenH264 bileşeni: Cisco'nun resmi ikilisi pakette DAĞITILMAZ; kullanıcı isterse
# uygulama onu doğrudan Cisco'dan indirir. Pakette yalnızca Cisco'nun ikili lisans metni (bildirim
# için) ve pf-ffmpeg'e derlenen ara katmanın kullandığı OpenH264 C API başlıklarının BSD-2 lisansı
# bulunur. Ayrıntı: docs/OPENH264-ARCHITECTURE.md, docs/OPENH264-LICENSING.md.
OPENH264_COMPONENT = {
    "version": "2.7.0",
    "url": "https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2",
    "bz2_sha256": "44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980",
    "so_sha256": "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3",
    "license_file": "src-tauri/licenses/openh264-BINARY_LICENSE.txt",
    "license_sha256": "bd9f363c5ea11ef723d0304cddacb5273c43c0e1194097c7a045d05273635418",
    "license_url": "https://www.openh264.org/BINARY_LICENSE.txt",
}

APPIMAGE_RUNTIME_TAG = "20251108"
APPIMAGE_RUNTIME_BIN_SHA256 = "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
APPIMAGE_RUNTIME_SRC_URL = f"https://github.com/AppImage/type2-runtime/archive/refs/tags/{APPIMAGE_RUNTIME_TAG}.tar.gz"
APPIMAGE_RUNTIME_SRC_SHA256 = "4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95"

# scripts/appimage/licenses/ altındaki sabitlenmiş özgün lisans metinleri
APPIMAGE_LICENSE_FILES = [
    (
        "type2-runtime",
        APPIMAGE_RUNTIME_TAG,
        "MIT",
        "Copyright (c) 2004-23 probonopd",
        "type2-runtime-20251108-LICENSE.txt",
        "aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1",
        "https://raw.githubusercontent.com/AppImage/type2-runtime/20251108/LICENSE",
        True,
    ),
    (
        "libfuse",
        "3.15.0",
        "LGPL-2.1-only",
        "libfuse authors (patched with patches/libfuse/mount.c.diff)",
        "libfuse-3.15.0-LGPL2.txt",
        "dc626520dcd53a22f727af3ee42c770e56c97a64fe3adb063799d8ab032fe551",
        "https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz",
        True,
    ),
    (
        "squashfuse",
        "0.5.2",
        "BSD-2-Clause",
        "Dave Vasilevsky / squashfuse contributors",
        "squashfuse-0.5.2-LICENSE.txt",
        "9e909cc8a8ba27b1a649c964cf9eda37de911f3138c2b64e6d2f01703904ac13",
        "https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz",
        True,
    ),
    (
        "musl",
        "1.2.5",
        "MIT",
        "Copyright (c) 2005-2020 Rich Felker, et al. (Alpine 3.21 musl-dev)",
        "musl-1.2.5-COPYRIGHT.txt",
        "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af",
        "https://musl.libc.org/releases/musl-1.2.5.tar.gz",
        False,
    ),
    (
        "zstd",
        "1.5.x/1.6.0 (Alpine 3.21 zstd-static)",
        "BSD-3-Clause OR GPL-2.0-only",
        "Meta Platforms, Inc. and affiliates (BSD-3-Clause selected)",
        "zstd-LICENSE.txt",
        "7055266497633c9025b777c78eb7235af13922117480ed5c674677adc381c9d8",
        "https://github.com/facebook/zstd",
        False,
    ),
    (
        "zlib",
        "1.4 (Alpine 3.21 zlib-static)",
        "Zlib",
        "Jean-loup Gailly and Mark Adler",
        "zlib-1.4-LICENSE.txt",
        "e32ff4e00d9d94930537635291da39e7e612703334bf6fde8c7f1686fe8a45a2",
        "https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.xz",
        False,
    ),
    (
        "mimalloc",
        "2.1.x (Alpine 3.21 mimalloc-dev)",
        "MIT",
        "Copyright (c) 2018-2021 Microsoft Corporation, Daan Leijen",
        "mimalloc-LICENSE.txt",
        "19c99805e7a44a34b297a75d1edea9985e300066dfc024d5c99d4236d4573b5d",
        "https://github.com/microsoft/mimalloc",
        False,
    ),
]

SYSTEM_LIBS = [
    ("glibc (libc.so.6 / libm.so.6)", ">= 2.35", "LGPL-2.1-or-later", "OS runtime (not bundled)"),
    ("libwebkit2gtk-4.1 / libjavascriptcoregtk-4.1", "4.1", "LGPL-2.1-or-later / BSD-2-Clause", "OS runtime (not bundled)"),
    ("libgtk-3 / libgdk-3 / libgdk_pixbuf-2.0", "3.x", "LGPL-2.1-or-later", "OS runtime (not bundled)"),
    ("libcairo / libglib-2.0 / libgobject-2.0 / libgio-2.0", "system", "LGPL-2.1-or-later / MPL-1.1", "OS runtime (not bundled)"),
    ("libsoup-3.0", "3.0", "LGPL-2.0-or-later", "OS runtime (not bundled)"),
    ("libdbus-1", "1.x", "AFL-2.1 OR GPL-2.0-or-later", "OS runtime (not bundled)"),
    ("libgcc_s", "system", "GPL-3.0-or-later WITH GCC-exception-3.1", "OS runtime (not bundled)"),
]

NOTICE_NAME_RX = re.compile(
    r"^(?:licen[cs]e|copying|notice|copyright|authors|patents|unlicense|ofl)(?:[.\-_].*)?$",
    re.I,
)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# --- SPDX ayrıştırıcı (OR / AND / WITH / parantez desteği) ---
def _tokenize_spdx(expr: str) -> list[str]:
    norm = expr.replace("/", " OR ")
    return re.findall(r"\(|\)|\bAND\b|\bOR\b|\bWITH\b|[A-Za-z0-9.\-+_]+", norm)


class _SpdxParser:
    def __init__(self, tokens: list[str]):
        self.toks = tokens
        self.pos = 0

    def peek(self) -> str | None:
        return self.toks[self.pos] if self.pos < len(self.toks) else None

    def eat(self, expected: str | None = None) -> str:
        t = self.toks[self.pos]
        if expected is not None and t != expected:
            raise ValueError(f"SPDX sözdizimi: beklenen {expected}, gelen {t}")
        self.pos += 1
        return t

    def parse_or(self):
        node = self.parse_and()
        while self.peek() == "OR":
            self.eat("OR")
            node = ("OR", node, self.parse_and())
        return node

    def parse_and(self):
        node = self.parse_atom()
        while self.peek() == "AND":
            self.eat("AND")
            node = ("AND", node, self.parse_atom())
        return node

    def parse_atom(self):
        t = self.peek()
        if t == "(":
            self.eat("(")
            node = self.parse_or()
            self.eat(")")
            return node
        ident = self.eat()
        if self.peek() == "WITH":
            self.eat("WITH")
            exc = self.eat()
            return ("ATOM", f"{ident} WITH {exc}")
        return ("ATOM", ident)


def _eval_spdx_options(node) -> list[set[str]]:
    """SPDX ağacını seçilebilir lisans kümesi seçeneklerine (DNF) açar."""
    kind = node[0]
    if kind == "ATOM":
        return [{node[1]}]
    if kind == "OR":
        return _eval_spdx_options(node[1]) + _eval_spdx_options(node[2])
    if kind == "AND":
        left = _eval_spdx_options(node[1])
        right = _eval_spdx_options(node[2])
        return [a | b for a in left for b in right]
    raise ValueError(f"bilinmeyen düğüm: {kind}")


def evaluate_main_app_license(expr: str) -> tuple[bool, str, bool]:
    """Ana ikili / arayüz için SPDX ifadesini değerlendirir.
    Döner: (uygun_mu, seçilen_seçenek, mpl_içeriyor_mu)
    """
    if not expr or expr == "UNKNOWN":
        return (False, "UNKNOWN", False)
    if expr.startswith("FILE:"):
        # Özel lisans dosyası: manuel beyaz liste dışında dağıtım için reddedilir.
        return (True, expr, False)
    try:
        tokens = _tokenize_spdx(expr)
        tree = _SpdxParser(tokens).parse_or()
        options = _eval_spdx_options(tree)
    except Exception:
        return (False, f"PARSE_ERROR:{expr}", False)

    valid_options: list[set[str]] = []
    for opt in options:
        if all(atom.split(" WITH ")[0] in PERMISSIVE_AND_ALLOWED for atom in opt):
            valid_options.append(opt)
    if not valid_options:
        return (False, f"DISALLOWED:{expr}", False)

    def rank(opt: set[str]) -> tuple[int, int, str]:
        has_mpl = 1 if any(a.startswith("MPL-") for a in opt) else 0
        best = min((PREFERENCE_ORDER.index(a) if a in PREFERENCE_ORDER else 99 for a in opt), default=99)
        return (has_mpl, len(opt), f"{best:02d}:" + " AND ".join(sorted(opt)))

    chosen = sorted(valid_options, key=rank)[0]
    chosen_str = " AND ".join(sorted(chosen))
    has_mpl = any(a.startswith("MPL-") for a in chosen)
    return (True, chosen_str, has_mpl)


def verify_appimage_license_files() -> None:
    base = ROOT / "scripts/appimage/licenses"
    for comp, _ver, _lic, _copy, fname, expected_sha, _url, _req in APPIMAGE_LICENSE_FILES:
        p = base / fname
        if not p.is_file():
            raise RuntimeError(f"Eksik AppImage lisans dosyası: {p}")
        got = sha256_bytes(p.read_bytes())
        if got != expected_sha:
            raise RuntimeError(f"AppImage lisans SHA-256 uyuşmuyor ({comp} {fname}): beklenen {expected_sha}, gelen {got}")
    rt_txt = (base / "type2-runtime-20251108-LICENSE.txt").read_text(encoding="utf-8")
    if "Copyright (c) 2004-23 probonopd" not in rt_txt:
        raise RuntimeError("AppImage type2-runtime LICENSE içinde özgün telif satırı eksik!")


def parse_ffmpeg_sources() -> tuple[list[tuple[str, str, str, str, str]], list[tuple[str, str, str, str, str]]]:
    text = (ROOT / "scripts/build-ffmpeg.sh").read_text(encoding="utf-8")
    bundled, build_only = [], []
    for m in re.finditer(r'"([a-z0-9]+)\|([^|]+)\|([^|]+)\|([^|]+)\|([0-9a-f]{64})\|([^"]+)"', text):
        name, ver, _file, url, sha, _key = m.groups()
        if name in ("meson", "ninja"):
            build_only.append((name, ver, "Apache-2.0", url, sha))
        else:
            lic, _ = SIDE_LICENSES.get(name, ("UNKNOWN", url))
            bundled.append((name, ver, lic, url, sha))
    return bundled, build_only


def parse_lame_info() -> tuple[str, str, str]:
    text = (ROOT / "scripts/build-lame.sh").read_text(encoding="utf-8")
    ver = re.search(r'^VER="([^"]+)"', text, re.M)
    sha = re.search(r'^SHA="([0-9a-f]{64})"', text, re.M)
    url = re.search(r'^URL="([^"]+)"', text, re.M)
    v = ver.group(1) if ver else "unknown"
    u = url.group(1).replace("${VER}", v).replace("${FILE}", f"lame-{v}.tar.gz") if url else ""
    return (v, sha.group(1) if sha else "", u)


def collect_cargo_classified() -> tuple[list[dict], list[dict]]:
    """Cargo.lock içindeki paketleri Linux x86_64 gerçek statik çalışma zamanı vs yalnızca derleme/test olarak ayırır."""
    raw_meta = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT,
        text=True,
    )
    meta = json.loads(raw_meta)
    ws_ids = set(meta["workspace_members"])
    pkg_by_nv: dict[tuple[str, str], dict] = {}
    for p in meta["packages"]:
        if p["id"] in ws_ids:
            continue
        pkg_by_nv[(p["name"], p["version"])] = p

    # Gerçek Linux x86_64 normal (runtime) bağımlılık grafiği
    tree_out = subprocess.check_output(
        [
            "cargo",
            "tree",
            "-p",
            "pathfinder",
            "--target",
            TARGET_TRIPLE,
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ],
        cwd=ROOT,
        text=True,
    )
    runtime_nv: set[tuple[str, str]] = set()
    for line in tree_out.splitlines():
        parts = line.strip().split()
        if len(parts) >= 2 and parts[1].startswith("v"):
            runtime_nv.add((parts[0], parts[1][1:]))

    # Doğrudan çalışma alanı bağımlılık adları
    direct_names: set[str] = set()
    for p in meta["packages"]:
        if p["id"] in ws_ids:
            for d in p.get("dependencies", []):
                if d.get("kind") is None:
                    direct_names.add(d["name"])

    static_runtime: list[dict] = []
    build_or_other: list[dict] = []

    for (name, ver), p in sorted(pkg_by_nv.items(), key=lambda kv: (kv[0][0].lower(), kv[0][1])):
        lic = p.get("license") or (f"FILE:{p['license_file']}" if p.get("license_file") else "UNKNOWN")
        target_kinds = {k for t in p.get("targets", []) for k in t.get("kind", [])}
        is_proc_macro_only = target_kinds == {"proc-macro"} or (
            "proc-macro" in target_kinds and not (target_kinds & {"lib", "rlib", "staticlib", "cdylib"})
        )
        in_linux_runtime = (name, ver) in runtime_nv and not is_proc_macro_only
        manifest_dir = pathlib.Path(p["manifest_path"]).parent
        authors = p.get("authors") or []
        repo = p.get("repository") or f"https://crates.io/crates/{name}/{ver}"
        rec = {
            "name": name,
            "version": ver,
            "ecosystem": "cargo",
            "direct": name in direct_names,
            "license_expression": lic,
            "license_file": p.get("license_file"),
            "manifest_dir": str(manifest_dir),
            "authors": authors,
            "source_url": f"https://static.crates.io/crates/{name}/{name}-{ver}.crate",
            "repository": repo,
        }
        # `[patch.crates-io]`: depodaki değiştirilmiş kopya. Kaynağı özgün arşiv değildir.
        if p["source"] is None:
            changes = manifest_dir / "PATHFINDER.md"
            if not changes.is_file():
                raise RuntimeError(f"Değiştirilmiş paketin değişiklik listesi yok: {changes}")
            rec["modified"] = changes.relative_to(ROOT).as_posix()
            rec["original_url"] = rec["source_url"]
            rec["source_url"] = f"{PUBLIC_REPO}/tree/v{VERSION}/{manifest_dir.relative_to(ROOT).as_posix()}"
        if in_linux_runtime:
            ok, chosen, is_mpl = evaluate_main_app_license(lic)
            if not ok:
                raise RuntimeError(f"Dağıtılan Linux Rust paketinde izin dışı/bilinmeyen lisans: {name} {ver} ({lic})")
            rec["distribution_class"] = "static_app_rust"
            rec["packages"] = ["tar.gz", "AppImage", "deb"]
            rec["chosen_license"] = chosen
            rec["is_mpl"] = is_mpl
            rec["corresponding_source_required"] = is_mpl
            static_runtime.append(rec)
        else:
            rec["distribution_class"] = "build_or_dev_only"
            rec["packages"] = []
            rec["chosen_license"] = lic
            rec["is_mpl"] = "MPL-" in lic
            rec["corresponding_source_required"] = False
            build_or_other.append(rec)

    return static_runtime, build_or_other


def collect_npm_classified() -> tuple[list[dict], list[dict]]:
    """package.json + package-lock.json içinden gerçek ön yüz çalışma zamanı vs yalnızca derleme/test paketlerini ayırır."""
    pkg = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))
    lock = json.loads((ROOT / "package-lock.json").read_text(encoding="utf-8"))
    packages = lock.get("packages", {})

    direct_runtime = set(pkg.get("dependencies", {}).keys())
    runtime_closure: set[str] = set()

    def walk(name: str):
        if name in runtime_closure:
            return
        info = packages.get(f"node_modules/{name}")
        if not info:
            return
        runtime_closure.add(name)
        for dep in info.get("dependencies", {}).keys():
            walk(dep)

    for dep in sorted(direct_runtime):
        walk(dep)

    bundled_runtime: list[dict] = []
    build_only: list[dict] = []
    seen_all: set[tuple[str, str]] = set()

    for path_key, info in sorted(packages.items()):
        if not path_key:
            continue
        name = path_key.split("node_modules/")[-1]
        ver = str(info.get("version", ""))
        if (name, ver) in seen_all:
            continue
        seen_all.add((name, ver))
        lic = str(info.get("license", "UNKNOWN"))
        in_runtime = name in runtime_closure and not info.get("dev", False)
        rec = {
            "name": name,
            "version": ver,
            "ecosystem": "npm",
            "direct": name in direct_runtime,
            "license_expression": lic,
            "node_dir": str(ROOT / "node_modules" / name),
            "source_url": info.get("resolved") or f"https://www.npmjs.com/package/{name}/v/{ver}",
        }
        if in_runtime:
            ok, chosen, is_mpl = evaluate_main_app_license(lic)
            if not ok:
                raise RuntimeError(f"Gömülü arayüz npm paketinde izin dışı/bilinmeyen lisans: {name} {ver} ({lic})")
            rec["distribution_class"] = "bundled_frontend"
            rec["packages"] = ["tar.gz", "AppImage", "deb"]
            rec["chosen_license"] = chosen
            rec["is_mpl"] = is_mpl
            rec["corresponding_source_required"] = is_mpl
            bundled_runtime.append(rec)
        else:
            rec["distribution_class"] = "build_or_dev_only"
            rec["packages"] = []
            rec["chosen_license"] = lic
            rec["is_mpl"] = "MPL-" in lic
            rec["corresponding_source_required"] = False
            build_only.append(rec)

    bundled_runtime.sort(key=lambda r: (r["name"].lower(), r["version"]))
    build_only.sort(key=lambda r: (r["name"].lower(), r["version"]))
    return bundled_runtime, build_only


# `pf-office` içine gömülen yazı tipleri: (ad, sürüm, lisans, dosya kalıbı, lisans dosyası, metinde geçmesi gerekenler, kaynak).
OFFICE_FONT_DIR = ROOT / "crates/pf-office/fonts"
OFL_TEXT = "SIL OPEN FONT LICENSE Version 1.1"
OFFICE_FONTS = [
    ("Caladea", "1.002", "Apache-2.0", "Caladea-*.ttf", "LICENSE-Caladea.txt",
     ["Huerta Tipografia", "Version 2.0, January 2004"], "https://github.com/huertatipografica/Caladea"),
    ("Carlito", "1.103", "OFL-1.1", "Carlito-*.ttf", "LICENSE-Carlito.txt",
     ["tyPoland Lukasz Dziedzic", OFL_TEXT], "https://github.com/googlefonts/carlito"),
    ("DejaVu Sans", "2.37", "Bitstream-Vera", "DejaVuSans*.ttf", "LICENSE-DejaVu.txt",
     ["Bitstream, Inc.", "Tavmjung Bah"], "https://dejavu-fonts.github.io/"),
    ("Liberation Fonts", "2.1.5", "OFL-1.1", "Liberation*.ttf", "LICENSE-Liberation.txt",
     ["Red Hat, Inc.", OFL_TEXT], "https://github.com/liberationfonts/liberation-fonts"),
    ("Pathfinder Narrow Sans", "1.0", "OFL-1.1", "PathfinderNarrowSans-*.ttf", "LICENSE-Liberation.txt",
     ["Red Hat, Inc.", "modified version of Liberation Sans", OFL_TEXT],
     "https://github.com/liberationfonts/liberation-fonts"),
    ("STIX Two Math", "2.12", "OFL-1.1", "STIXTwoMath-*.ttf", "LICENSE-STIX-OFL.txt",
     ["The STIX Fonts Project Authors", OFL_TEXT], "https://github.com/stipub/stixfonts"),
]


def office_font_records() -> list[dict]:
    """Gömülü yazı tipleri. Listede olmayan bir dosya ya da GPL'li Liberation Sans Narrow kabul edilmez."""
    rest = {f.name for f in OFFICE_FONT_DIR.glob("*.[to]tf")}
    out = []
    for name, ver, lic, pattern, text_file, needles, url in OFFICE_FONTS:
        files = {f.name for f in OFFICE_FONT_DIR.glob(pattern)}
        text = (OFFICE_FONT_DIR / text_file).read_text(encoding="utf-8")
        missing = [n for n in needles if n not in text]
        if not files or missing or any("LiberationSansNarrow" in f for f in files):
            raise RuntimeError(f"Gömülü yazı tipi ya da lisans metni beklenen değil: {name} {missing}")
        rest -= files
        out.append({
            "name": name, "version": ver, "ecosystem": "font", "direct": True,
            "license_expression": lic, "chosen_license": lic, "is_mpl": False,
            "distribution_class": "bundled_frontend", "packages": ["tar.gz", "AppImage", "deb"],
            "source_url": url, "corresponding_source_required": False,
            "files": sorted(files), "text_file": text_file,
        })
    if rest:
        raise RuntimeError(f"Lisansı yazılmamış gömülü yazı tipi: {sorted(rest)}")
    return out


# `pf-office` içine gömülen, başkasından alınmış veri tabloları: (ad, sürüm, dosyalar, metinde geçmesi gereken,
# kaynak, alınan şey). Hepsi Apache-2.0'dır; özgün bildirim `scripts/licenses/<ad>-<sürüm>.NOTICE.txt`.
OFFICE_DIR = ROOT / "crates/pf-office"
OFFICE_TABLES = [
    ("docx4j", "17.3.0", ["fonts/satir-olculeri.txt", "src/lookalikes.txt", "src/drawing/warps.txt"],
     "Copyright 2007-2025 Plutext Pty Ltd", "https://github.com/plutext/docx4j/tree/docx4j-17.3.0",
     "Yazı tiplerinin satır ölçüleri (`word-line-metrics.properties`; `lookalikes.txt`te bir bölümü) ve ECMA-376'nın "
     "eğri yazı tanımları (`presetTextWarpDefinitions.xml`), başka biçimde yazılmış"),
    ("apache-poi", "5.5.1", ["src/drawing/presets.txt"],
     "The Apache Software Foundation", "https://github.com/apache/poi/tree/REL_5_5_1",
     "ECMA-376'nın hazır şekil tanımları (`presetShapeDefinitions.xml`), başka biçimde yazılmış"),
]
# Kendi ölçtüğümüz sayılar; nereden okundukları crates/pf-office/fonts/README.md'de.
OWN_TABLES = {"fonts/formul-olculeri.txt", "fonts/harf-araliklari.txt", "fonts/harf-genislikleri.txt"}


def office_table_records() -> list[dict]:
    """Gömülü veri tabloları. Kaynağı yukarıda yazılmamış bir tablo kabul edilmez."""
    found = {
        f.relative_to(OFFICE_DIR).as_posix()
        for part in ("fonts", "src")
        for f in (OFFICE_DIR / part).rglob("*")
        if f.is_file() and f.suffix not in (".rs", ".md", ".ttf", ".otf") and not f.name.startswith("LICENSE-")
    }
    known = OWN_TABLES.union(*(files for _, _, files, *_ in OFFICE_TABLES))
    if found != known:
        raise RuntimeError(f"Kaynağı yazılmamış ya da eksik veri tablosu (OFFICE_TABLES): {sorted(found ^ known)}")
    out = []
    for name, ver, files, needle, url, what in OFFICE_TABLES:
        notice = ROOT / "scripts/licenses" / f"{name}-{ver}.NOTICE.txt"
        if needle not in notice.read_text(encoding="utf-8"):
            raise RuntimeError(f"Veri tablosunun bildirimi beklenen değil: {name}")
        out.append({
            "name": name, "version": ver, "ecosystem": "data", "direct": True,
            "license_expression": "Apache-2.0", "chosen_license": "Apache-2.0", "is_mpl": False,
            "distribution_class": "bundled_frontend", "packages": ["tar.gz", "AppImage", "deb"],
            "source_url": url,
            "corresponding_source_required": False, "files": files, "what": what,
        })
    return out


def find_notice_files(dir_path: pathlib.Path, extra_rel: str | None = None) -> list[pathlib.Path]:
    found: list[pathlib.Path] = []
    if not dir_path.is_dir():
        return found
    for entry in sorted(dir_path.iterdir()):
        if entry.is_file() and NOTICE_NAME_RX.match(entry.name):
            found.append(entry)
    if extra_rel:
        ep = dir_path / extra_rel
        if ep.is_file() and ep not in found:
            found.append(ep)
    return found


def extract_copyright_lines(text: str) -> list[str]:
    out = []
    for line in text.splitlines():
        s = line.strip()
        if re.search(r"copyright|\(c\)|©|all rights reserved", s, re.I) and len(s) <= 180:
            if s not in out:
                out.append(s)
        if len(out) >= 3:
            break
    return out


# Üst dizindeki özgün metinler, .crate içindeki .cargo_vcs_info.json revizyonundan.
WORKSPACE_NOTICES = {
    "webview2-com-0.39.1": [
        "edc2caf886175ccaebe86078c9cfe1ae2a187328",
        "LICENSE",
        "0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73"
    ],
    "webview2-com-sys-0.39.1": [
        "edc2caf886175ccaebe86078c9cfe1ae2a187328",
        "LICENSE",
        "0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73"
    ],
    "alloc-stdlib-0.2.4": [
        "ae42d22078b98549e987d2f03d12df7b984fde47",
        "LICENSE",
        "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae"
    ],
    "alloc-stdlib-0.3.0": [
        "0a81fd6928ea3b33c8cd484aa4575d50ffb98012",
        "LICENSE",
        "c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae"
    ],
    "dlopen2-0.8.2": [
        "cc80e4a0a90d499b677fdf7743699b4b3a43a989",
        "LICENSE",
        "39fa265207450e77c62e90c5594a06c085b655d8374c7ced4bf7894b6bd95dd2"
    ],
    "enough-0.4.5": [
        "ca2a13c48e270aba990b11d96879b7774d799c92",
        "LICENSE-MIT",
        "ffa509f359743823fe3cdba2c4dc8feee00be8f07ab299fbbe2b5a50d6ed1ecf"
    ],
    "profiling-1.0.18": [
        "8271551172eb6fa4cba47369aedd93790c623df9",
        "LICENSE-MIT",
        "c8167fdeeed46d3f244d3f85c5bf998ce889343691c32be2c61a8bc4b5c08333"
    ],
    "quantette-0.6.0": [
        "066855ad3efb4143c3b901c812f80b9b17f8f303",
        "LICENSE-MIT",
        "8f2b430687de9562bfac3b9c2e58d5989d2f0b95772928e94c23a942878c919a"
    ],
    "vorbis_rs-0.5.6": [
        "6934784e7188e98dd053370c79604c72b201e97a",
        "LICENSE",
        "86c9ae504639a2a0e68f46f244a95daa9011b955aa0d02cf70f09c06d10e26e4"
    ],
    "roman-numerals-rs-3.1.0": [
        "ec81337f99d8b557a6fce10f674c054050551444",
        "LICENCE.rst",
        "c744ffc7e120b22e6620b613298dc003a2613c0ae489ee414fb1d473f24f916f"
    ],
    # Depoda ayrı lisans dosyası yok; lisans README'nin son bölümündedir.
    "glidesort-0.1.2": [
        "c4df9518ec23a424a867b3d50967f0aaafe3c0fd",
        "README.md",
        "08961b3f37120e88e205e2def4af6da46f9eba8700fa80553fd0b8d8bb3d208a"
    ]
}


# Aynı depodan çıkan paketler tek lisans dosyasını paylaşır: (depo commit'i, paketler,
# [(depodaki dosya, scripts/licenses'teki ad, SHA-256)]). İlk dosya lisans, ötekiler NOTICE'tir.
SHARED_NOTICES = [
    (
        "9dfd3a08500b7896045f907433cf7b4b02434fad",
        ["typst-0.15.1", "typst-eval-0.15.1", "typst-html-0.15.1", "typst-layout-0.15.1", "typst-library-0.15.1",
         "typst-pdf-0.15.1", "typst-realize-0.15.1", "typst-svg-0.15.1", "typst-syntax-0.15.1", "typst-timing-0.15.1",
         "typst-utils-0.15.1"],
        [("LICENSE", "typst-0.15.1", "62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a"),
         ("NOTICE", "typst-0.15.1.NOTICE", "1778244777547c281b6f5fa9fc0c18ab21f8d4491c803f64e09046800f5fcb26")],
    ),
    (
        "3ffdf0588cf98050aad6edba51ca70162e1fb5b5",
        ["krilla-0.8.2", "krilla-svg-0.8.1"],
        [("LICENSE_MIT", "krilla-0.8.2", "9d1eb142840c7acfd5511b4dd298cece3f0053f5809228906445cd8a3365592f"),
         ("NOTICE.md", "krilla-0.8.2.NOTICE", "7aa87a70e18c9c160b5a14e24b46a8e407858b21fed635920c701657b4bd7976")],
    ),
    (
        "8273dfb09d493971b7bb12fe614d740cdc857175",
        ["wasmi-1.1.0", "wasmi_collections-1.1.0", "wasmi_core-1.1.0", "wasmi_ir-1.1.0"],
        [("LICENSE-MIT", "wasmi-1.1.0", "172bc1497507c1c363496bc23b0f16de8fa8e94befa85db6c8d9fa790e0a8657")],
    ),
]


def collect_notices(out_dir: pathlib.Path) -> dict:
    """Tüm dağıtılan bileşenlerin özgün telif/lisans/NOTICE metinlerini ve inventory.json dosyasını üretir."""
    verify_appimage_license_files()
    static_rust, cargo_build = collect_cargo_classified()
    bundled_npm, npm_build = collect_npm_classified()
    ff_bundled, ff_build = parse_ffmpeg_sources()
    lame_ver, lame_sha, lame_url = parse_lame_info()

    out_dir.mkdir(parents=True, exist_ok=True)
    app_notices_dir = out_dir / "app" / "notices"
    app_notices_dir.mkdir(parents=True, exist_ok=True)
    frontend_dir = out_dir / "app" / "frontend"
    frontend_dir.mkdir(parents=True, exist_ok=True)

    # 1. Ön yüz (React, React DOM, IBM Plex Sans, i18next, Tauri vb.) — her paketin özgün dosyası kendi adıyla saklanır
    frontend_index_rows: list[str] = []
    for rec in bundled_npm:
        pkg_dir = pathlib.Path(rec["node_dir"])
        files = find_notice_files(pkg_dir)
        if not files:
            raise RuntimeError(f"Gömülü ön yüz paketinde özgün LICENSE/NOTICE dosyası bulunamadı: {rec['name']}@{rec['version']}")
        safe = rec["name"].replace("@", "").replace("/", "__")
        saved_rel: list[str] = []
        copyrights: list[str] = []
        hashes: dict[str, str] = {}
        for f in files:
            raw = f.read_bytes()
            dst = frontend_dir / f"{safe}-{rec['version']}-{f.name}"
            dst.write_bytes(raw)
            rel_s = dst.relative_to(out_dir).as_posix()
            saved_rel.append(rel_s)
            hashes[rel_s] = sha256_bytes(raw)
            copyrights.extend(extract_copyright_lines(raw.decode("utf-8", errors="ignore")))
        rec["notice_files"] = saved_rel
        rec["notice_sha256"] = hashes
        rec["copyright_summary"] = copyrights[:3]
        rec["verified"] = True
        rec.pop("node_dir", None)
        frontend_index_rows.append(
            f"| `{rec['name']}` | `{rec['version']}` | {rec['chosen_license']} | "
            + ", ".join(f"`{r}`" for r in saved_rel)
            + " |"
        )

    # Office belgeleri için gömülen yazı tipleri
    fonts_dir = out_dir / "app" / "fonts"
    fonts_dir.mkdir(parents=True, exist_ok=True)
    office_fonts = office_font_records()
    font_index_rows: list[str] = []
    for rec in office_fonts:
        raw = (OFFICE_FONT_DIR / rec.pop("text_file")).read_bytes()
        dst = fonts_dir / f"{rec['name'].replace(' ', '-')}-{rec['version']}-LICENSE.txt"
        dst.write_bytes(raw)
        rel_s = dst.relative_to(out_dir).as_posix()
        rec["notice_files"] = [rel_s]
        rec["notice_sha256"] = {rel_s: sha256_bytes(raw)}
        rec["copyright_summary"] = extract_copyright_lines(raw.decode("utf-8", errors="ignore"))[:3]
        rec["verified"] = True
        font_index_rows.append(f"| {rec['name']} | `{rec['version']}` | {rec['chosen_license']} | `{rel_s}` |")

    # Aynı motora gömülen, başkasından alınmış veri tabloları
    data_dir = out_dir / "app" / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    office_tables = office_table_records()
    data_index_rows: list[str] = []
    for rec in office_tables:
        rec.pop("what")
        ident = f"{rec['name']}-{rec['version']}"
        rec["notice_sha256"] = {}
        for kind, src in (("NOTICE", ROOT / "scripts/licenses" / f"{ident}.NOTICE.txt"), ("LICENSE", ROOT / "LICENSE-APACHE")):
            raw = src.read_bytes()
            (data_dir / f"{ident}-{kind}.txt").write_bytes(raw)
            rec["notice_sha256"][f"app/data/{ident}-{kind}.txt"] = sha256_bytes(raw)
        rec["notice_files"] = list(rec["notice_sha256"])
        rec["copyright_summary"] = extract_copyright_lines((out_dir / rec["notice_files"][0]).read_text(encoding="utf-8"))[:1]
        rec["verified"] = True
        data_index_rows.append(
            f"| {rec['name']} | `{rec['version']}` | {rec['chosen_license']} | "
            + ", ".join(f"`{pathlib.PurePath(f).name}`" for f in rec["files"]) + " | "
            + ", ".join(f"`{f}`" for f in rec["notice_files"]) + " |"
        )

    # Zorunlu ön yüz telif metinleri doğrulaması (React Meta + IBM Plex Sans OFL 1.1)
    react_lic = (frontend_dir / f"react-{next(r['version'] for r in bundled_npm if r['name']=='react')}-LICENSE").read_text(encoding="utf-8")
    if "Meta Platforms, Inc." not in react_lic:
        raise RuntimeError("React LICENSE içinde Meta telif satırı doğrulanamadı!")
    rdom_lic = (frontend_dir / f"react-dom-{next(r['version'] for r in bundled_npm if r['name']=='react-dom')}-LICENSE").read_text(encoding="utf-8")
    if "Meta Platforms, Inc." not in rdom_lic:
        raise RuntimeError("React DOM LICENSE içinde Meta telif satırı doğrulanamadı!")
    ibm_lic = (frontend_dir / f"fontsource__ibm-plex-sans-{next(r['version'] for r in bundled_npm if r['name']=='@fontsource/ibm-plex-sans')}-LICENSE").read_text(encoding="utf-8")
    if "IBM Corp." not in ibm_lic or "SIL OPEN FONT LICENSE Version 1.1" not in ibm_lic:
        raise RuntimeError("@fontsource/ibm-plex-sans LICENSE içinde IBM telifi veya tam SIL OFL 1.1 metni doğrulanamadı!")

    # 2. Statik Rust çalışma zamanı paketleri — birebir aynı metinler SHA-256 ile tekilleştirilir,
    #    farklı telif sahibi içeren her metin ve her NOTICE dosyası ayrı korunur.
    dedup_map: dict[str, str] = {}
    rust_index_rows: list[str] = []
    missing_notice_crates: list[str] = []

    for rec in static_rust:
        crate_dir = pathlib.Path(rec["manifest_dir"])
        files = find_notice_files(crate_dir, rec.get("license_file"))
        if rec.get("modified"):
            files.append(ROOT / rec["modified"])
        # Rust paketinin üst dizinindeki lisans, gömülü veri ve C kodunu kapsamayabilir.
        embedded = {
            'hayro-cmap': ['assets/LICENSE.txt'],
            'libdeflate-sys': ['libdeflate/COPYING'],
            'libwebp-sys': ['vendor/COPYING', 'vendor/PATENTS'],
            'libflac-sys': ['flac/COPYING.Xiph', 'ogg/COPYING'],
            'aotuv_lancer_vorbis_sys': ['ogg_vendor/COPYING', 'vorbis_vendor/COPYING'],
            'ogg_next_sys': ['ogg_vendor/COPYING'],
            'rfd': ['src/backend/xdg_desktop_portal/window_identifier/LICENSE'],
            'tracing-core': ['src/spin/LICENSE']
        }.get(rec["name"], [])
        for rel in embedded:
            files.append(crate_dir / rel)
        rec["embedded_notices"] = {}
        ident = f"{rec['name']}-{rec['version']}"
        workspace = WORKSPACE_NOTICES.get(ident)
        shared = [(rev, src, name, want) for rev, idents, texts in SHARED_NOTICES if ident in idents for src, name, want in texts]
        if workspace:
            shared = [(workspace[0], workspace[1], ident, workspace[2])]
        notice = None
        for revision, source, name, expected in shared:
            vcs = json.loads((crate_dir / ".cargo_vcs_info.json").read_text())
            path = ROOT / "scripts/licenses" / (name + ".txt")
            if vcs["git"]["sha1"] != revision or sha256_bytes(path.read_bytes()) != expected:
                raise RuntimeError(f"Üst dizin lisans kaynağı değişti: {ident}")
            if notice is None:
                rec["workspace_notice_url"] = f"{rec['repository']}/blob/{revision}/{source}"
                notice = path
            files.append(path)
        saved_rel = []
        copyrights = []
        hashes = {}
        if not files:
            # Üst akış .crate arşivinde ayrı LICENSE dosyası yoksa (ör. Servo selectors/dtoa-short),
            # lib.rs başındaki özgün lisans/telif yorum başlığını denetle ve kaydet.
            for cand in (crate_dir / "src/lib.rs", crate_dir / "lib.rs"):
                if cand.is_file():
                    head = "\n".join(cand.read_text(encoding="utf-8", errors="ignore").splitlines()[:25])
                    if re.search(r"mozilla public license|copyright|license", head, re.I):
                        header_lines = [l for l in head.splitlines() if l.strip().startswith(("//", "/*", "*"))]
                        if header_lines:
                            raw = (f"Extracted verbatim header from {rec['name']} {rec['version']} ({cand.relative_to(crate_dir).as_posix()}):\n\n"
                                   + "\n".join(header_lines) + "\n").encode("utf-8")
                            h = sha256_bytes(raw)
                            if h not in dedup_map:
                                dst = app_notices_dir / f"{rec['name']}-{rec['version']}-header-{h[:8]}.txt"
                                dst.write_bytes(raw)
                                dedup_map[h] = dst.relative_to(out_dir).as_posix()
                            saved_rel.append(dedup_map[h])
                            hashes[dedup_map[h]] = h
                            copyrights.extend(extract_copyright_lines(raw.decode("utf-8", errors="ignore")))
                            break
            if not saved_rel:
                missing_notice_crates.append(f"{rec['name']}@{rec['version']} ({rec['license_expression']})")
        for f in files:
            raw = f.read_bytes()
            h = sha256_bytes(raw)
            if h not in dedup_map:
                safe_name = re.sub(r"[^A-Za-z0-9._\-]+", "_", f.name)
                out_name = f"{rec['name']}-{rec['version']}-{safe_name}-{h[:8]}.txt"
                dst = app_notices_dir / out_name
                dst.write_bytes(raw)
                dedup_map[h] = dst.relative_to(out_dir).as_posix()
            rel_s = dedup_map[h]
            if f.is_relative_to(ROOT / "scripts/licenses"):
                if f == notice:
                    rec["workspace_notice_file"] = rel_s
                original = None
            else:
                original = f.relative_to(crate_dir).as_posix()
            if original in embedded:
                rec["embedded_notices"][original] = rel_s
            saved_rel.append(rel_s)
            hashes[rel_s] = h
            copyrights.extend(extract_copyright_lines(raw.decode("utf-8", errors="ignore")))
        rec["notice_files"] = saved_rel
        rec["notice_sha256"] = hashes
        rec["copyright_summary"] = copyrights[:3] or rec.get("authors", [])[:2]
        rec["verified"] = bool(saved_rel)
        rec.pop("manifest_dir", None)
        rust_index_rows.append(
            f"| `{rec['name']}`{' (modified by Pathfinder)' if rec.get('modified') else ''} | `{rec['version']}` | {rec['chosen_license']} | "
            + (", ".join(f"`{r}`" for r in saved_rel) if saved_rel else "Cargo.toml SPDX metadata only")
            + " |"
        )

    if missing_notice_crates:
        raise RuntimeError(f"Özgün bildirim bulunamayan paketler: {missing_notice_crates}")

    # Tüm kritik Rust lisansları (mozjpeg/IJG, tauri) ve en az bir tam MPL-2.0 metni toplanmış olmalı
    mpl_full_seen = False
    for rec in static_rust:
        if rec["name"] in ("mozjpeg", "mozjpeg-sys", "tauri") and not rec["notice_files"]:
            raise RuntimeError(f"Kritik Rust paketinde özgün lisans dosyası bulunamadı: {rec['name']}@{rec['version']}")
        if rec["is_mpl"]:
            for rel_f in rec["notice_files"]:
                if "Mozilla Public License Version 2.0" in (out_dir / rel_f).read_text(encoding="utf-8", errors="ignore"):
                    mpl_full_seen = True
    if any(r["is_mpl"] for r in static_rust) and not mpl_full_seen:
        raise RuntimeError("Dağıtılan MPL-2.0 paketleri için tam Mozilla Public License Version 2.0 metni toplanamadı!")

    # 3. AppImage özgün lisans metinlerini kopyala ve SHA-256 doğrula
    appimage_dst = out_dir / "appimage"
    appimage_dst.mkdir(parents=True, exist_ok=True)
    appimage_entries: list[dict] = []
    for comp, ver, lic, copy_s, fname, expected_sha, url, req_src in APPIMAGE_LICENSE_FILES:
        src_p = ROOT / "scripts/appimage/licenses" / fname
        raw = src_p.read_bytes()
        assert sha256_bytes(raw) == expected_sha
        dst = appimage_dst / fname
        dst.write_bytes(raw)
        appimage_entries.append({
            "name": comp,
            "version": ver,
            "ecosystem": "appimage-runtime",
            "direct": comp == "type2-runtime",
            "distribution_class": "appimage_runtime",
            "packages": ["AppImage"],
            "license_expression": lic,
            "chosen_license": "BSD-3-Clause" if comp == "zstd" else lic,
            "copyright_summary": [copy_s],
            "notice_files": [f"appimage/{fname}"],
            "notice_sha256": {f"appimage/{fname}": expected_sha},
            "source_url": url,
            "corresponding_source_required": req_src,
            "verified": True,
        })

    # 3b. İsteğe bağlı Cisco OpenH264 bileşeninin lisans metni (ikili pakette yok)
    bl_raw = (ROOT / OPENH264_COMPONENT["license_file"]).read_bytes()
    if sha256_bytes(bl_raw) != OPENH264_COMPONENT["license_sha256"]:
        raise RuntimeError("Cisco OpenH264 BINARY_LICENSE metni değişmiş!")
    oh_dir = out_dir / "openh264"
    oh_dir.mkdir(parents=True, exist_ok=True)
    (oh_dir / "openh264-BINARY_LICENSE.txt").write_bytes(bl_raw)
    (oh_dir / "README.txt").write_text(
        "Optional OpenH264 component (not included in this package)\n"
        "===========================================================\n\n"
        "Pathfinder packages do not contain Cisco's OpenH264 binary or any OpenH264 encoder code.\n"
        "pf-ffmpeg contains only a small Pathfinder loader (MIT OR Apache-2.0) compiled against the\n"
        "OpenH264 C API headers (BSD-2-Clause, see ../ffmpeg/openh264-2.7.0-LICENSE).\n\n"
        "If you choose to download the component in Settings, Pathfinder fetches Cisco's official\n"
        f"binary directly from Cisco:\n  {OPENH264_COMPONENT['url']}\n"
        f"  (.bz2 SHA-256 {OPENH264_COMPONENT['bz2_sha256']},\n"
        f"   .so SHA-256 {OPENH264_COMPONENT['so_sha256']})\n"
        "That binary is provided by Cisco under the license in openh264-BINARY_LICENSE.txt\n"
        f"({OPENH264_COMPONENT['license_url']}).\n\n"
        "OpenH264 Video Codec provided by Cisco Systems, Inc.\n",
        encoding="utf-8",
    )
    optional_entries = [{
        "name": "openh264-cisco-binary",
        "version": OPENH264_COMPONENT["version"],
        "ecosystem": "c-native",
        "direct": True,
        "distribution_class": "optional_user_download",
        "packages": [],
        "license_expression": "BSD-2-Clause",
        "chosen_license": "BSD-2-Clause",
        "notes": "Not distributed. Downloaded by the user, on request, directly from Cisco; Cisco's BINARY_LICENSE (incl. AVC/H.264 patent terms) applies.",
        "source_url": OPENH264_COMPONENT["url"],
        "source_sha256": OPENH264_COMPONENT["bz2_sha256"],
        "notice_files": ["openh264/openh264-BINARY_LICENSE.txt", "openh264/README.txt"],
        "notice_sha256": {"openh264/openh264-BINARY_LICENSE.txt": OPENH264_COMPONENT["license_sha256"]},
        "corresponding_source_required": False,
        "verified": True,
    }]

    # 4. app/INDEX.md yaz
    idx_lines = [
        "# Bundled Application Third-Party Notices Index",
        "",
        "Verbatim license, copyright, and NOTICE texts collected from the exact distributed",
        f"{SYSTEM} `{TARGET_TRIPLE}` frontend packages ({len(bundled_npm)}) and statically linked",
        f"Rust runtime crates ({len(static_rust)}; {len(dedup_map)} unique notice files preserved).",
        "",
        "## Bundled Frontend & Font Packages (`app/frontend/`)",
        "",
        "| Package | Version | Chosen License | Verbatim Notice Files |",
        "|---|---|---|---|",
        *frontend_index_rows,
        "",
        "## Fonts Embedded for Office Documents (`app/fonts/`)",
        "",
        "| Font | Version | License | Verbatim License File |",
        "|---|---|---|---|",
        *font_index_rows,
        "",
        "## Data Tables Embedded for Office Documents (`app/data/`)",
        "",
        "Numbers and shape definitions taken from these projects and rewritten in another form.",
        "",
        "| Source | Version | License | Tables in `crates/pf-office` | Verbatim Files |",
        "|---|---|---|---|---|",
        *data_index_rows,
        "",
        f"## Statically Linked {SYSTEM} Runtime Rust Crates (`app/notices/`)",
        "",
        "| Crate | Version | Chosen License | Verbatim Notice Files |",
        "|---|---|---|---|",
        *rust_index_rows,
        "",
    ]
    (out_dir / "app" / "INDEX.md").write_text("\n".join(idx_lines), encoding="utf-8")

    # 5. Tam 7 sınıflı makine-okunur envanter (inventory.json)
    sidecar_entries = [
        {
            "name": n,
            "version": v,
            "ecosystem": "c-native",
            "direct": n == "ffmpeg",
            "distribution_class": "sidecar_pf_ffmpeg",
            "packages": ["tar.gz", "AppImage", "deb"],
            "license_expression": lic,
            "chosen_license": "MIT" if lic == "Apache-2.0 OR MIT" else lic,
            "source_url": url,
            "source_sha256": sha,
            "corresponding_source_required": True,
            "verified": True,
        }
        for n, v, lic, url, sha in ff_bundled
    ]
    lame_entry = {
        "name": "libmp3lame",
        "version": lame_ver,
        "ecosystem": "c-native",
        "direct": True,
        "distribution_class": "dynamic_lame",
        "packages": ["tar.gz", "AppImage", "deb"],
        "license_expression": "LGPL-2.0-or-later",
        "chosen_license": "LGPL-2.0-or-later",
        "source_url": lame_url,
        "source_sha256": lame_sha,
        "notice_files": [f"lame/lame-{lame_ver}-COPYING"],
        "corresponding_source_required": True,
        "verified": True,
    }
    build_entries = []
    for r in cargo_build:
        r2 = dict(r)
        r2.pop("manifest_dir", None)
        build_entries.append(r2)
    for r in npm_build:
        r2 = dict(r)
        r2.pop("node_dir", None)
        build_entries.append(r2)
    for n, v, lic, url, sha in ff_build:
        build_entries.append({
            "name": n,
            "version": v,
            "ecosystem": "build-tool",
            "direct": True,
            "distribution_class": "build_or_dev_only",
            "packages": [],
            "license_expression": lic,
            "chosen_license": lic,
            "source_url": url,
            "source_sha256": sha,
            "corresponding_source_required": False,
        })
    system_entries = [
        {
            "name": n,
            "version": v,
            "ecosystem": "system-linux",
            "direct": True,
            "distribution_class": "system_provided",
            "packages": [],
            "license_expression": lic,
            "chosen_license": lic,
            "notes": note,
            "corresponding_source_required": False,
        }
        for n, v, lic, note in SYSTEM_LIBS
    ]

    if WINDOWS:
        # Linux paketlerine özgü kayıtlar Windows paketinde yok; paket türü de farklı.
        appimage_entries, optional_entries, system_entries = [], [], []
        for r in [*static_rust, *bundled_npm, *office_fonts, *office_tables, *sidecar_entries, lame_entry]:
            if r.get("packages"):
                r["packages"] = ["setup.exe", "zip"]
        lame_entry["notice_files"] = [f"ffmpeg/lame-{lame_ver}-COPYING"]

    inventory = {
        "schema_version": 1,
        "target": TARGET_TRIPLE,
        "summary": {
            "static_app_rust": len(static_rust),
            "static_app_rust_unique_notices": len(dedup_map),
            "static_app_rust_without_file": len(missing_notice_crates),
            "bundled_frontend": len(bundled_npm) + len(office_fonts) + len(office_tables),
            "sidecar_pf_ffmpeg": len(sidecar_entries),
            "dynamic_lame": 1,
            "appimage_runtime": len(appimage_entries),
            "build_or_dev_only": len(build_entries),
            "system_provided": len(system_entries),
            "mpl2_linux_runtime_crates": sum(1 for r in static_rust if r["is_mpl"]),
            "optional_user_download": len(optional_entries),
        },
        "components": (
            static_rust
            + bundled_npm
            + office_fonts
            + office_tables
            + sidecar_entries
            + [lame_entry]
            + appimage_entries
            + optional_entries
            + build_entries
            + system_entries
        ),
    }
    (out_dir / "inventory.json").write_text(json.dumps(inventory, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return inventory["summary"]


def generate_markdown() -> str:
    verify_appimage_license_files()
    static_rust, cargo_build = collect_cargo_classified()
    bundled_npm, npm_build = collect_npm_classified()
    ff_bundled, ff_build = parse_ffmpeg_sources()
    lame_ver, lame_sha, lame_url = parse_lame_info()

    mpl_runtime = [r for r in static_rust if r["is_mpl"]]
    mpl_build_cargo = [r for r in cargo_build if r["is_mpl"]]
    mpl_build_npm = [r for r in npm_build if r["is_mpl"]]
    ijg_runtime = [r for r in static_rust if "IJG" in r["license_expression"]]
    ofl_runtime = [r for r in bundled_npm if "OFL" in r["license_expression"]]

    lines: list[str] = []
    lines.append("# Third-Party Licenses & Notices (Üçüncü Taraf Lisans Bildirimleri)")
    lines.append("")
    lines.append("> Bu dosya `scripts/gen-licenses.py --write` ile gerçek Linux `x86_64` dağıtım")
    lines.append("> grafiğinden otomatik üretilir ve `scripts/check.sh` içinde denetlenir (`scripts/gen-licenses.py --check`).")
    lines.append("> İkili paketlerde her dağıtılan bileşenin özgün telif/lisans/NOTICE metinleri `licenses/`")
    lines.append("> dizininde (`licenses/app/INDEX.md`, `licenses/ffmpeg/`, `licenses/lame/`, `licenses/openh264/`, `licenses/appimage/`,")
    lines.append("> `licenses/inventory.json`) ve karşılık kaynak bilgileri `SOURCE-OFFER.txt` içinde sunulur.")
    lines.append("")
    lines.append("Pathfinder kaynak kodu **MIT** (`LICENSE-MIT`) veya **Apache-2.0** (`LICENSE-APACHE`)")
    lines.append("altında çift lisanslıdır. Ana `pathfinder` ikilisinde statik bağlı GPL/AGPL veya salt-LGPL")
    lines.append("bağımlılık bulunmaz.")
    lines.append("")
    lines.append("## Dağıtım Sınıfları Özeti (`x86_64-unknown-linux-gnu`)")
    lines.append("")
    lines.append("| Sınıf | Sayı | Dağıtılan Paketler | Açıklama |")
    lines.append("|---|---:|---|---|")
    lines.append(f"| 1. Ana uygulamaya statik bağlanan Rust/yerel kod | {len(static_rust)} | `.tar.gz`, `AppImage`, `.deb` | `cargo tree --target {TARGET_TRIPLE} -e normal` (proc-macro hariç) |")
    lines.append(f"| 2. Tauri arayüzüne gömülen JS/CSS/fontlar | {len(bundled_npm)} | `.tar.gz`, `AppImage`, `.deb` | React, React DOM, IBM Plex Sans (OFL-1.1), i18next, Tauri API |")
    patches = [p.read_text(encoding="utf-8") for p in (ROOT / "scripts/ffmpeg/patches").glob("*.patch")]
    ff_patches = sum(p.startswith("From ") for p in patches)
    ff_own = len(patches) - ff_patches
    lines.append(f"| 3. Ayrı yan ikili `pf-ffmpeg` bileşenleri | {len(ff_bundled)} | `.tar.gz`, `AppImage`, `.deb` | FFmpeg 9.1 (LGPL-2.1+), henüz sürüme girmemiş {ff_patches} upstream düzeltmesi ve {ff_own} kendi ekimizle (`scripts/ffmpeg/patches`) + statik kodlayıcı/çözücüler |")
    lines.append("| 4. Ayrı yüklenen `libmp3lame.so.0` | 1 | `.tar.gz`, `AppImage`, `.deb` | Yamasız LAME 4.1 (LGPL-2.0+), `dlopen` ile dinamik yüklenir |")
    lines.append(f"| 5. AppImage çalışma zamanı ve statik kütüphaneleri | {len(APPIMAGE_LICENSE_FILES)} | Yalnızca `AppImage` | `type2-runtime` {APPIMAGE_RUNTIME_TAG} + musl, libfuse 3.15.0 (LGPL-2.1), squashfuse, zstd, zlib, mimalloc |")
    lines.append(f"| 6. Yalnızca derleme/test/diğer hedef araçları | {len(cargo_build) + len(npm_build) + len(ff_build)} | Dağıtılmaz | proc-macro, build/dev crate'ler, npm devDependencies (`lightningcss` vb.), `meson`/`ninja` |")
    lines.append(f"| 7. Sistem kütüphaneleri | {len(SYSTEM_LIBS)} | Dağıtılmaz (OS sağlar) | `glibc >= 2.35`, `libwebkit2gtk-4.1`, `libgtk-3`, `libsoup-3.0`, `libdbus-1` vb. |")
    lines.append("")
    lines.append("## 1. Ayrı Yan İkili, Paylaşımlı Kütüphane ve AppImage Çalışma Zamanı")
    lines.append("")
    lines.append("### A. LAME Paylaşımlı Kütüphanesi (`libmp3lame.so.0`)")
    lines.append("")
    lines.append(f"- **LAME {lame_ver}** — **LGPL-2.0-or-later** (`SHA-256: {lame_sha}`)")
    lines.append(f"- Üst kaynak: {lame_url}")
    lines.append("- Ana `pathfinder` ikilisine statik bağlanmaz; çalışma zamanında `dlopen` ile yüklenir ve kullanıcı tarafından uyumlu bir derlemeyle değiştirilebilir.")
    lines.append(f"- Özgün metin: `licenses/lame/lame-4.1-COPYING`; karşılık kaynak arşivi: `{SOURCE_ARCHIVE}`.")
    lines.append("")
    lines.append("### B. `pf-ffmpeg` Yan İkilisi (`scripts/build-ffmpeg.sh`)")
    lines.append("")
    lines.append(f"`pf-ffmpeg`, ana sürece bağlanmayan ayrı bir yürütülebilir yan ikilidir (`--disable-gpl`, `--disable-nonfree`, `--disable-version3`, `--disable-network`, yalnızca `file`/`pipe`). Özgün lisans metinleri ve `buildconf.txt` her pakette `licenses/ffmpeg/` altında, tam karşılık kaynaklar `{SOURCE_ARCHIVE}` içinde sunulur.")
    lines.append("")
    lines.append("| Bileşen | Sürüm | Lisans | Üst Kaynak | Arşiv SHA-256 |")
    lines.append("|---|---|---|---|---|")
    for name, ver, lic, url, sha in ff_bundled:
        shown = f"{lic} (yalnızca C API başlıkları / headers only)" if name == "openh264" else lic
        lines.append(f"| `{name}` | `{ver}` | {shown} | {url} | `{sha[:16]}…` |")
    lines.append("")
    lines.append("> **OpenH264:** `pf-ffmpeg` Cisco'nun OpenH264 kodunu içermez. OpenH264 2.7.0 kaynak arşivinden yalnızca C API başlıkları (BSD-2-Clause, `licenses/ffmpeg/openh264-2.7.0-LICENSE`) Pathfinder'ın kendi ara katmanına (`scripts/ffmpeg/openh264-shim/pf_openh264.c`, MIT OR Apache-2.0) derlenir. / *`pf-ffmpeg` contains no OpenH264 code; only the BSD-2-Clause C API headers are compiled into Pathfinder's own loader.*")
    lines.append("")
    lines.append("### B2. İsteğe Bağlı Bileşen: Cisco OpenH264 İkilisi (Dağıtılmaz / Not Distributed)")
    lines.append("")
    lines.append(f"- Cisco'nun resmi ikilisi (`{OPENH264_COMPONENT['version']}`) hiçbir Pathfinder paketinde yoktur. Kullanıcı isterse uygulama onu Ayarlar'dan, doğrudan Cisco'dan indirir: {OPENH264_COMPONENT['url']} (`.bz2` SHA-256 `{OPENH264_COMPONENT['bz2_sha256'][:16]}…`, `.so` SHA-256 `{OPENH264_COMPONENT['so_sha256'][:16]}…`).")
    lines.append(f"- İndirilen ikiliye Cisco'nun lisansı uygulanır: {OPENH264_COMPONENT['license_url']} (tam metin: `licenses/openh264/openh264-BINARY_LICENSE.txt` ve uygulama içinde). *Cisco's binary is not distributed with Pathfinder; when you download it, Cisco's BINARY_LICENSE applies.*")
    lines.append("- **Patent notu / Patent note:** Cisco'nun AVC/H.264 patent lisansı yalnızca Cisco'nun kendi dağıttığı ikiliyi kapsar (`https://www.openh264.org/faq.html`). FFmpeg'in yerleşik çözücüleri (H.264, HEVC dahil), donanım kodlayıcıları (NVENC, VAAPI, Vulkan) ve AAC bu kapsamın dışındadır. Pathfinder ücretsiz, ticari olmayan bir açık kaynak projedir; bir hak sahibi itiraz ederse ilgili biçim ya da bileşen kaldırılır. *Cisco's patent license covers only Cisco's own binary. FFmpeg's built-in decoders, hardware encoders and AAC are outside it. Pathfinder is a free, non-commercial open-source project; if a rights holder objects, the affected format or component will be removed.*")
    lines.append("")
    lines.append(f"### C. AppImage Çalışma Zamanı (Yalnızca `.AppImage` — `type2-runtime` {APPIMAGE_RUNTIME_TAG})")
    lines.append("")
    lines.append(f"- İkili SHA-256: `{APPIMAGE_RUNTIME_BIN_SHA256}` | Kaynak arşivi SHA-256: `{APPIMAGE_RUNTIME_SRC_SHA256}`")
    lines.append(f"- Özgün tam lisans metni (`Copyright (c) 2004-23 probonopd` ve üçüncü taraf listesi dahil) ile tüm statik kütüphane bildirimleri `licenses/appimage/` altında, `type2-runtime` + `libfuse 3.15.0` + `squashfuse 0.5.2` karşılık kaynakları ve yeniden bağlama adımları `{SOURCE_ARCHIVE}` içinde sunulur.")
    lines.append("")
    lines.append("| Bileşen | Sürüm | Lisans | Özgün Bildirim Dosyası (`licenses/appimage/`) |")
    lines.append("|---|---|---|---|")
    for comp, ver, lic, _copy, fname, _sha, _url, _req in APPIMAGE_LICENSE_FILES:
        lines.append(f"| `{comp}` | `{ver}` | {lic} | `{fname}` |")
    lines.append("")
    lines.append("## 2. Özel Bildirim ve Kaynak Erişimi Gerektiren Lisanslar")
    lines.append("")
    lines.append("### A. Gömülü Ön Yüz ve Yazı Tipleri (`licenses/app/frontend/`)")
    lines.append("")
    lines.append("| Paket | Sürüm | Lisans | Not |")
    lines.append("|---|---|---|---|")
    for r in bundled_npm:
        note = "IBM Corp. telifi + tam SIL OFL 1.1 metni" if "OFL" in r["license_expression"] else (
            "Meta Platforms, Inc. telifi + tam MIT metni" if r["name"] in ("react", "react-dom", "scheduler") else "Özgün paket LICENSE/NOTICE metni"
        )
        lines.append(f"| `{r['name']}` | `{r['version']}` | {r['chosen_license']} | {note} |")
    lines.append("")
    lines.append("Word, Excel, PowerPoint ve OpenDocument belgeleri için ana programa gömülen yazı tipleri (`crates/pf-office/fonts`; tam metinler `licenses/app/fonts/`):")
    lines.append("")
    lines.append("| Yazı tipi | Sürüm | Lisans | Dosya | Not |")
    lines.append("|---|---|---|---:|---|")
    for r in office_font_records():
        note = "Liberation Sans 2.1.5'ten daraltılmış, adı değiştirilmiş sürüm (`scripts/fonts/make-narrow.py`)" if r["name"].startswith("Pathfinder") else "Değiştirilmedi"
        lines.append(f"| {r['name']} | `{r['version']}` | {r['chosen_license']} | {len(r['files'])} | {note} |")
    lines.append("")
    lines.append("Aynı motora gömülen, başka projelerden alınmış veri tabloları (`crates/pf-office`; özgün NOTICE ve lisans metinleri `licenses/app/data/`):")
    lines.append("")
    lines.append("| Kaynak | Sürüm | Lisans | Tablolar | Alınan |")
    lines.append("|---|---|---|---|---|")
    for r in office_table_records():
        files = ", ".join(f"`{f}`" for f in r["files"])
        lines.append(f"| [{r['name']}]({r['source_url']}) | `{r['version']}` | {r['chosen_license']} | {files} | {r['what']} |")
    lines.append("")
    lines.append("### B. Dağıtılan Linux Çalışma Zamanı MPL-2.0 Bileşenleri (MPL-2.0 §3.2)")
    lines.append("")
    lines.append(f"Linux `x86_64` `pathfinder` ikilisine statik bağlanan **{len(mpl_runtime)}** MPL-2.0 Rust paketi aşağıdadır. Pathfinder bu paketlerin hiçbirinde kaynak dosyası değişikliği yapmaz (`modifications: none`); her paketin tam kaynak arşivi aşağıdaki sabitlenmiş crates.io adreslerinden ve `{SOURCE_ARCHIVE}` içindeki `mpl-crates/` dizininden erişilebilir.")
    lines.append(f"*(Not: `{len(mpl_build_cargo)}` derleme-zamanı proc-macro crate'i [`cssparser-macros`] ve `{len(mpl_build_npm)}` yalnızca geliştirme/derleme aracı npm paketi [`lightningcss*`] son ikiliye gömülmez.)*")
    lines.append("")
    lines.append("| Crate | Sürüm | Değişiklik | Kaynak Arşivi (crates.io) |")
    lines.append("|---|---|---|---|")
    for r in mpl_runtime:
        lines.append(f"| `{r['name']}` | `{r['version']}` | Yok | {r['source_url']} |")
    lines.append("")
    lines.append("### C. Diğer Özel Bildirimler")
    lines.append("")
    lines.append("- **SIL Open Font License 1.1** (`https://openfontlicense.org/`): " + ", ".join(f"`{r['name']}` ({r['version']})" for r in ofl_runtime) + " — IBM Corp. telif bildirimi ve tam OFL 1.1 metni `licenses/app/frontend/` içinde sunulur. Carlito, Liberation, Pathfinder Narrow Sans ve STIX Two Math metinleri `licenses/app/fonts/` içindedir.")
    lines.append("- **Independent JPEG Group (IJG):** " + ", ".join(f"`{r['name']}` ({r['version']})" for r in ijg_runtime) + ' — *"This software is based in part on the work of the Independent JPEG Group."*' )
    lines.append("- **Unicode-3.0** (`https://www.unicode.org/license.txt`): `icu_*`, `unicode-normalization`, `yoke`, `zerovec` vb. (özgün metinler `licenses/app/notices/` içinde).")
    lines.append("")
    lines.append(f"## 3. Ana Uygulamaya Statik Bağlanan Rust Bağımlılıkları (`{TARGET_TRIPLE}`, {len(static_rust)} paket)")
    lines.append("")
    lines.append("| Paket | Sürüm | SPDX İfadesi | Seçilen Lisans |")
    lines.append("|---|---|---|---|")
    for r in static_rust:
        note = f" (değiştirildi: `{r['modified']}`)" if r.get("modified") else ""
        lines.append(f"| `{r['name']}`{note} | `{r['version']}` | {r['license_expression']} | {r['chosen_license']} |")
    lines.append("")
    lines.append(f"## 4. Yalnızca Derleme / Test / Diğer Hedef Bağımlılıkları ({len(cargo_build)} Cargo + {len(npm_build)} npm + {len(ff_build)} araç — Dağıtılmaz)")
    lines.append("")
    lines.append("<details>")
    lines.append("<summary>Tam derleme/test bağımlılık listesi (son kullanıcı ikilisine girmez)</summary>")
    lines.append("")
    lines.append("| Ekosistem | Paket | Sürüm | Lisans |")
    lines.append("|---|---|---|---|")
    for r in cargo_build:
        lines.append(f"| cargo | `{r['name']}` | `{r['version']}` | {r['license_expression']} |")
    for r in npm_build:
        lines.append(f"| npm | `{r['name']}` | `{r['version']}` | {r['license_expression']} |")
    for n, v, lic, _url, _sha in ff_build:
        lines.append(f"| build-tool | `{n}` | `{v}` | {lic} |")
    lines.append("")
    lines.append("</details>")
    lines.append("")
    lines.append("## 5. Sistem Tarafından Sağlanan Kütüphaneler (Paketle Dağıtılmaz)")
    lines.append("")
    lines.append("| Kütüphane | Sürüm / Koşul | Lisans | Not |")
    lines.append("|---|---|---|---|")
    for n, v, lic, note in SYSTEM_LIBS:
        lines.append(f"| `{n}` | `{v}` | {lic} | {note} |")
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--write", action="store_true")
    g.add_argument("--check", action="store_true")
    g.add_argument("--collect-notices", metavar="DIR", help="Özgün telif/lisans/NOTICE metinlerini ve inventory.json dosyasını DIR altına toplar")
    args = ap.parse_args()

    if args.collect_notices:
        summary = collect_notices(pathlib.Path(args.collect_notices).resolve())
        print("Collected notices:", json.dumps(summary, ensure_ascii=False))
        return 0

    expected = generate_markdown()
    if args.write:
        OUT.write_text(expected, encoding="utf-8")
        print(f"Wrote {OUT} ({len(expected)} bytes)")
        return 0
    if not OUT.exists():
        print(f"HATA: {OUT} bulunamadı; `python3 scripts/gen-licenses.py --write` çalıştırın.", file=sys.stderr)
        return 1
    actual = OUT.read_text(encoding="utf-8")
    if actual != expected:
        print(
            "HATA: THIRD_PARTY_LICENSES.md bağımlılıklarla güncel değil; "
            "`python3 scripts/gen-licenses.py --write` çalıştırın.",
            file=sys.stderr,
        )
        return 1
    print("THIRD_PARTY_LICENSES.md ve AppImage/SPDX lisans kuralları güncel.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
