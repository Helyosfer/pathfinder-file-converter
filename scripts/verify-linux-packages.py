#!/usr/bin/env python3
"""Üretilen 5 Linux x86_64 yayın arşivini ve SHA256SUMS.txt dosyasını sıfırdan
yeniden açarak sürüm, ELF/GLIBC, sembol, protokol, özgün lisans/telif,
AppImage runtime, karşılık kaynak arşivi ve gizlilik yönünden doğrular.

Kullanım:
  python3 scripts/verify-linux-packages.py --dir dist-linux [--max-glibc 2.35]
  python3 scripts/verify-linux-packages.py --dir dist-linux --self-test-negative
"""

import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent

EXPECTED_APPIMAGE_LICENSES = {
    "type2-runtime-20251108-LICENSE.txt": "aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1",
    "libfuse-3.15.0-LGPL2.txt": "dc626520dcd53a22f727af3ee42c770e56c97a64fe3adb063799d8ab032fe551",
    "squashfuse-0.5.2-LICENSE.txt": "9e909cc8a8ba27b1a649c964cf9eda37de911f3138c2b64e6d2f01703904ac13",
    "musl-1.2.5-COPYRIGHT.txt": "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af",
    "zstd-LICENSE.txt": "7055266497633c9025b777c78eb7235af13922117480ed5c674677adc381c9d8",
    "zlib-1.4-LICENSE.txt": "e32ff4e00d9d94930537635291da39e7e612703334bf6fde8c7f1686fe8a45a2",
    "mimalloc-LICENSE.txt": "19c99805e7a44a34b297a75d1edea9985e300066dfc024d5c99d4236d4573b5d",
}

FORBIDDEN_PRIVACY_PATTERNS = [
    ("PRIVATE_KEY_HEADER", re.compile(rb"-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE" + rb" KEY-----")),
    ("ACCESS_TOKEN", re.compile(rb"\b(?:" + rb"gh" + rb"p_|" + rb"gh" + rb"o_|github_" + rb"pat_|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9\-]{10,})")),
    ("URL_CREDENTIALS", re.compile(rb"https?://[^/\s:@]+:[^/\s@]+@")),
    ("USER_HOME_PATH", re.compile(rb"(?:/home/(?!runner/\.cargo/registry/src/)[a-zA-Z0-9._\-]+/|/Users/[a-zA-Z0-9._\-]+/|C:\\\\Users\\\\[a-zA-Z0-9._\-]+\\\\)")),
]


def choose_temp_root() -> str | None:
    """Önce yeterli alanı olan /dev/shm/pf'yi dener; yetersizse sistem geçici dizinine düşer."""
    shm = pathlib.Path("/dev/shm")
    if shm.is_dir() and os.access(shm, os.W_OK):
        st = os.statvfs(shm)
        free_mb = (st.f_bavail * st.f_frsize) / (1024 * 1024)
        if free_mb >= 1024:
            d = shm / "pf"
            d.mkdir(parents=True, exist_ok=True)
            return str(d)
    return None


def sha256_file(p: pathlib.Path) -> str:
    h = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_ver_tuple(v: str) -> tuple[int, ...]:
    return tuple(int(x) for x in v.split("."))


def check_elf_binaries(label: str, app: pathlib.Path, ff: pathlib.Path, lame: pathlib.Path, max_glibc: str) -> dict[str, str]:
    hashes = {}
    for name, p in [("pathfinder", app), ("pf-ffmpeg", ff), ("libmp3lame.so.0", lame)]:
        if not p.is_file():
            raise AssertionError(f"[{label}] eksik çalışma zamanı dosyası: {name} ({p})")
        mode = stat.S_IMODE(p.stat().st_mode)
        if (mode & 0o111) == 0:
            raise AssertionError(f"[{label}] çalıştırma izni eksik: {name} (mode={oct(mode)})")
        hashes[name] = sha256_file(p)

        # GLIBC üst sınırı
        out_t = subprocess.check_output(["objdump", "-T", str(p)], text=True)
        vers = sorted({m.group(1) for m in re.finditer(r"GLIBC_([0-9]+\.[0-9]+(?:\.[0-9]+)?)", out_t)}, key=parse_ver_tuple)
        if vers and parse_ver_tuple(vers[-1]) > parse_ver_tuple(max_glibc):
            raise AssertionError(f"[{label}] {name} GLIBC_{vers[-1]} > sınır GLIBC_{max_glibc}")

        # NEEDED kontrolü
        out_d = subprocess.check_output(["readelf", "-d", str(p)], text=True)
        needed = re.findall(r"Shared library: \[([^\]]+)\]", out_d)
        if name == "pathfinder":
            if any("lame" in n.lower() for n in needed):
                raise AssertionError(f"[{label}] pathfinder DT_NEEDED içinde lame bulundu: {needed}")
            if re.search(r"(?:lame_|hip_)", out_t, re.I):
                raise AssertionError(f"[{label}] pathfinder objdump -T içinde lame_/hip_ sembolü bulundu")
        else:
            allowed_side = {"libc.so.6", "libm.so.6", "libmvec.so.1", "ld-linux-x86-64.so.2"}
            bad = [n for n in needed if n not in allowed_side]
            if bad:
                raise AssertionError(f"[{label}] {name} beklenmeyen dinamik kütüphaneye bağlı: {bad}")

    # pf-ffmpeg protokol kapısı (yalnızca file & pipe)
    p_out = subprocess.check_output([str(ff), "-hide_banner", "-protocols"], text=True)
    protos = set()
    in_sec = False
    for line in p_out.splitlines():
        if line.startswith(("Input:", "Output:")):
            in_sec = True
            continue
        if in_sec and line.strip():
            protos.add(line.strip())
    if protos != {"file", "pipe"}:
        raise AssertionError(f"[{label}] pf-ffmpeg izin dışı protokol: {sorted(protos)}")

    return hashes


# Cargo.lock ile doğrulanmış özgün .crate içerikleri. Sürüm değişince tekrar incele.
EMBEDDED = {
    ('aotuv_lancer_vorbis_sys', '0.1.6', 'ogg_vendor/COPYING'): 'd2ab5758336489da61c12cc5bb757da5339c4ae9001f9bb0562b4370249af814',
    ('aotuv_lancer_vorbis_sys', '0.1.6', 'vorbis_vendor/COPYING'): '0c72574d90753e1eda1f21a83c1a04990e67b26bb56e01acf3ce241140518156',
    ('hayro-cmap', '0.1.2', 'assets/LICENSE.txt'): '742665db9c8e1bc72603c6d319ca3e90b83bd6d95202f0cd4ef11068a07a9c29',
    ('libdeflate-sys', '1.27.1', 'libdeflate/COPYING'): '4ad69099cb4374836fd27583d9991e2838cd86b6e4666ab26b2d32582c91e73a',
    ('libflac-sys', '0.3.4', 'flac/COPYING.Xiph'): '7866ee98760fc1f0156b4fe6bf530257e02be487ab3fd94e2b63799dd32d6b2c',
    ('libflac-sys', '0.3.4', 'ogg/COPYING'): 'd2ab5758336489da61c12cc5bb757da5339c4ae9001f9bb0562b4370249af814',
    ('libwebp-sys', '0.9.6', 'vendor/COPYING'): '5aec868f669e384a22372a4e8a1a6cd7d44c64cd451f960ca69cc170d1e13acf',
    ('libwebp-sys', '0.9.6', 'vendor/PATENTS'): 'cc3273e0694ea5896145e0677699b53471b03ea43021ddc50e7923fbb9f5023c',
    ('ogg_next_sys', '0.1.5', 'ogg_vendor/COPYING'): 'd2ab5758336489da61c12cc5bb757da5339c4ae9001f9bb0562b4370249af814',
    ('rfd', '0.18.0', 'src/backend/xdg_desktop_portal/window_identifier/LICENSE'): 'ae26bc7b1bc91fb8648f6a298decbb1a77090a56c9d04e2c23b8365e5f54acb5',
    ('tracing-core', '0.1.37', 'src/spin/LICENSE'): '58545fed1565e42d687aecec6897d35c6d37ccb71479a137c0deb2203e125c79',
}


def check_app_inventory(label, root, inv):
    remaining = set(EMBEDDED)
    workspace = {
        'alloc-stdlib-0.2.4': 'c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae',
        'alloc-stdlib-0.3.0': 'c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae',
        'dlopen2-0.8.2': '39fa265207450e77c62e90c5594a06c085b655d8374c7ced4bf7894b6bd95dd2',
        'enough-0.4.5': 'ffa509f359743823fe3cdba2c4dc8feee00be8f07ab299fbbe2b5a50d6ed1ecf',
        'profiling-1.0.18': 'c8167fdeeed46d3f244d3f85c5bf998ce889343691c32be2c61a8bc4b5c08333',
        'quantette-0.6.0': '8f2b430687de9562bfac3b9c2e58d5989d2f0b95772928e94c23a942878c919a',
        'vorbis_rs-0.5.6': '86c9ae504639a2a0e68f46f244a95daa9011b955aa0d02cf70f09c06d10e26e4',
    }
    seen = set()
    for rec in inv["components"]:
        if rec["distribution_class"] not in ("static_app_rust", "bundled_frontend"):
            continue
        hashes = rec["notice_sha256"]
        ident = f"{rec['name']}-{rec['version']}"
        if ident in workspace:
            if hashes.get(rec.get("workspace_notice_file")) != workspace[ident]:
                raise AssertionError(f"[{label}] üst dizin lisansı eksik veya bozuk: {ident}")
            seen.add(ident)
        if not hashes or set(rec["notice_files"]) != set(hashes):
            raise AssertionError(f"[{label}] bildirim listesi uyuşmuyor: {rec['name']}")
        for rel, digest in hashes.items():
            path = root / rel
            if not path.resolve().is_relative_to((root / "app").resolve()):
                raise AssertionError(f"[{label}] geçersiz bildirim yolu: {rel}")
            if not path.is_file() or sha256_file(path) != digest:
                raise AssertionError(f"[{label}] eksik veya bozuk bildirim: {rel}")
        for src, rel in rec.get("embedded_notices", {}).items():
            key = rec["name"], rec["version"], src
            if key not in remaining or hashes.get(rel) != EMBEDDED[key]:
                raise AssertionError(f"[{label}] gömülü lisans eşleşmedi: {key}")
            remaining.remove(key)
    if seen != set(workspace):
        raise AssertionError(f"[{label}] üst dizin kayıtları eksik: {set(workspace) - seen}")
    if remaining:
        raise AssertionError(f"[{label}] eksik gömülü bildirimler: {sorted(remaining)}")


def test_notice_directory(root):
    """Çıktının özel bir kopyasında her özgün metni ayrı ayrı kaldır."""
    inv = json.loads((root / "inventory.json").read_text(encoding="utf-8"))
    check_app_inventory("collected", root, inv)
    with tempfile.TemporaryDirectory(prefix="pf-embedded-") as td:
        tmp = pathlib.Path(td)
        shutil.copytree(root / "app", tmp / "app")
        tested = set()
        for rec in inv["components"]:
            files = list(rec.get("embedded_notices", {}).values())
            if "workspace_notice_file" in rec:
                files.append(rec["workspace_notice_file"])
            for rel in files:
                if rel in tested:
                    continue
                tested.add(rel)
                path = tmp / rel
                backup = tmp / "removed"
                path.rename(backup)
                try:
                    check_app_inventory("missing", tmp, inv)
                except AssertionError as e:
                    if str(e) != f"[missing] eksik veya bozuk bildirim: {rel}":
                        raise
                else:
                    raise RuntimeError(f"Eksik bildirim kabul edildi: {rel}")
                finally:
                    backup.rename(path)
    print(f"Nested and workspace notices PASS: {len(EMBEDDED)} nested references, {len(tested)} removal tests")


def check_docs_and_notices(label: str, doc_root: pathlib.Path, expect_appimage: bool) -> None:
    for req in [
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "THIRD_PARTY_LICENSES.md",
        "SOURCE-OFFER.txt",
        "licenses/inventory.json",
        "licenses/app/INDEX.md",
        "licenses/ffmpeg/buildconf.txt",
        "licenses/ffmpeg/ffmpeg-9.1-COPYING.LGPLv2.1",
        "licenses/lame/lame-4.1-COPYING",
    ]:
        p = doc_root / req
        if not p.is_file() or p.stat().st_size == 0:
            raise AssertionError(f"[{label}] eksik/boş lisans veya belge: {req}")

    # Ön yüz zorunlu özgün telifler: React (Meta), React DOM (Meta), IBM Plex Sans (IBM + OFL 1.1), i18next, Tauri
    fe_dir = doc_root / "licenses/app/frontend"
    if not fe_dir.is_dir():
        raise AssertionError(f"[{label}] licenses/app/frontend dizini eksik")
    fe_files = {p.name: p.read_text(encoding="utf-8", errors="ignore") for p in fe_dir.iterdir() if p.is_file()}

    def find_fe(pattern: str) -> str:
        rx = re.compile(pattern)
        matches = [txt for name, txt in fe_files.items() if rx.match(name)]
        if not matches:
            raise AssertionError(f"[{label}] eksik ön yüz lisans dosyası deseni: {pattern}")
        return "\n".join(matches)

    if "Meta Platforms, Inc." not in find_fe(r"^react-[0-9]"):
        raise AssertionError(f"[{label}] React lisansında Meta telif satırı eksik")
    if "Meta Platforms, Inc." not in find_fe(r"^react-dom-[0-9]"):
        raise AssertionError(f"[{label}] React DOM lisansında Meta telif satırı eksik")
    ibm_txt = find_fe(r"^fontsource__ibm-plex-sans-[0-9]")
    if "IBM Corp." not in ibm_txt or "SIL OPEN FONT LICENSE Version 1.1" not in ibm_txt:
        raise AssertionError(f"[{label}] IBM Plex Sans lisansında IBM telifi veya tam SIL OFL 1.1 metni eksik")
    find_fe(r"^i18next-[0-9]")
    find_fe(r"^tauri-apps__api-[0-9]")

    # inventory.json doğrulaması (7 sınıf + MPL-2.0)
    inv = json.loads((doc_root / "licenses/inventory.json").read_text(encoding="utf-8"))
    check_app_inventory(label, doc_root / "licenses", inv)
    s = inv.get("summary", {})
    if s.get("static_app_rust", 0) < 100 or s.get("bundled_frontend", 0) < 5 or s.get("mpl2_linux_runtime_crates", 0) < 1:
        raise AssertionError(f"[{label}] inventory.json özeti eksik/bozuk: {s}")

    # Rust notices içinde tam MPL-2.0 ve mozjpeg/IJG metni
    notices_dir = doc_root / "licenses/app/notices"
    if not notices_dir.is_dir():
        raise AssertionError(f"[{label}] licenses/app/notices dizini eksik")
    all_rust_txt = "\n".join(p.read_text(encoding="utf-8", errors="ignore") for p in notices_dir.iterdir() if p.is_file())
    if "Mozilla Public License Version 2.0" not in all_rust_txt:
        raise AssertionError(f"[{label}] Rust bildirimlerinde tam MPL-2.0 metni eksik")
    if "Independent JPEG Group" not in all_rust_txt:
        raise AssertionError(f"[{label}] Rust bildirimlerinde mozjpeg/IJG bildirimi eksik")

    # AppImage özgün LICENSE ve 6 statik bileşen kontrolü
    if expect_appimage:
        ai_dir = doc_root / "licenses/appimage"
        if not ai_dir.is_dir():
            raise AssertionError(f"[{label}] licenses/appimage dizini eksik")
        for fname, expected_sha in EXPECTED_APPIMAGE_LICENSES.items():
            fp = ai_dir / fname
            if not fp.is_file():
                raise AssertionError(f"[{label}] eksik AppImage lisans dosyası: {fname}")
            got = sha256_file(fp)
            if got != expected_sha:
                raise AssertionError(f"[{label}] AppImage lisans SHA-256 uyuşmuyor ({fname}): {got} != {expected_sha}")
        rt_txt = (ai_dir / "type2-runtime-20251108-LICENSE.txt").read_text(encoding="utf-8")
        if "Copyright (c) 2004-23 probonopd" not in rt_txt or "libfuse" not in rt_txt:
            raise AssertionError(f"[{label}] type2-runtime LICENSE telif veya üçüncü taraf listesi eksik")


def check_privacy_tree(label: str, root: pathlib.Path, skip_binary_globs: bool = False) -> None:
    for p in sorted(root.rglob("*")):
        if p.is_symlink() or not p.is_file():
            continue
        rel = p.relative_to(root).as_posix()
        if skip_binary_globs and rel.endswith((".tar.gz", ".tar.xz", ".tar.bz2", ".crate", ".asc", ".sig")):
            continue
        data = p.read_bytes()
        for cat, rx in FORBIDDEN_PRIVACY_PATTERNS:
            if rx.search(data):
                raise AssertionError(f"[{label}] gizlilik bulgusu ({cat}) @ {rel}")


def check_corresponding_source(src_tar: pathlib.Path, ver: str) -> None:
    with tempfile.TemporaryDirectory(prefix="pf-src-chk.", dir=choose_temp_root()) as td:
        td_p = pathlib.Path(td)
        with tarfile.open(src_tar, "r:gz") as tf:
            tf.extractall(td_p)
        top = td_p / f"pathfinder-{ver}-corresponding-source"
        if not top.is_dir():
            raise AssertionError(f"[corresponding-source] beklenen üst dizin yok: {top.name}")
        for req in [
            "manifest.json",
            "README-REBUILD.md",
            "SOURCE-OFFER.txt",
            "THIRD_PARTY_LICENSES.md",
            "buildconf.txt",
            "scripts/build-ffmpeg.sh",
            "scripts/build-lame.sh",
            "scripts/appimage/relink.sh",
            "scripts/appimage/Toolchain.Dockerfile",
            "scripts/package-linux.sh",
            "scripts/gen-licenses.py",
        ]:
            if not (top / req).is_file():
                raise AssertionError(f"[corresponding-source] eksik dosya: {req}")
        man = json.loads((top / "manifest.json").read_text(encoding="utf-8"))
        if man.get("pathfinder_version") != ver:
            raise AssertionError(f"[corresponding-source] manifest sürümü uyuşmuyor: {man.get('pathfinder_version')} != {ver}")
        if len(man.get("ffmpeg_and_lame_sources", [])) < 13:
            raise AssertionError("[corresponding-source] eksik ffmpeg/lame/araç kaynağı")
        if len(man.get("appimage_runtime_sources", [])) < 3:
            raise AssertionError("[corresponding-source] eksik appimage runtime kaynağı")
        if len(man.get("mpl2_linux_runtime_crates", [])) < 21:
            raise AssertionError("[corresponding-source] eksik MPL-2.0 crate arşivi")
        for group in ("ffmpeg_and_lame_sources", "appimage_runtime_sources", "mpl2_linux_runtime_crates"):
            for item in man[group]:
                fp = top / item["file"]
                if not fp.is_file():
                    raise AssertionError(f"[corresponding-source] eksik arşiv dosyası: {item['file']}")
                got = sha256_file(fp)
                if got != item["sha256"]:
                    raise AssertionError(f"[corresponding-source] SHA-256 uyuşmuyor ({item['file']}): {got} != {item['sha256']}")
                if item.get("signature_file") and not (top / item["signature_file"]).is_file():
                    raise AssertionError(f"[corresponding-source] eksik imza dosyası: {item['signature_file']}")
        # Gizlilik taraması (metin dosyaları)
        check_privacy_tree("corresponding-source", top, skip_binary_globs=True)


def verify_release_dir(dist_dir: pathlib.Path, max_glibc: str) -> dict:
    pkg_ver = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]
    tauri_ver = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))["version"]
    cargo_m = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)
    cargo_ver = cargo_m.group(1) if cargo_m else ""
    if not (pkg_ver == tauri_ver == cargo_ver):
        raise AssertionError(f"Sürüm uyuşmazlığı: package.json={pkg_ver}, tauri.conf.json={tauri_ver}, Cargo.toml={cargo_ver}")
    ver = pkg_ver

    expected_files = [
        f"pathfinder-{ver}-linux-x86_64.tar.gz",
        f"pathfinder-{ver}-linux-x86_64.AppImage",
        f"pathfinder_{ver}_amd64.deb",
        f"pathfinder-{ver}-linux-x86_64-licenses.tar.gz",
        f"pathfinder-{ver}-corresponding-source.tar.gz",
    ]
    sums_path = dist_dir / "SHA256SUMS.txt"
    if not sums_path.is_file():
        raise AssertionError("SHA256SUMS.txt bulunamadı")
    sum_entries: dict[str, str] = {}
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        m = re.match(r"^([0-9a-f]{64})\s+\*?(.+)$", line)
        if not m:
            raise AssertionError(f"SHA256SUMS.txt geçersiz satır: {line}")
        digest, fname = m.groups()
        if fname == "SHA256SUMS.txt":
            raise AssertionError("SHA256SUMS.txt kendi adını içermemeli")
        if fname in sum_entries:
            raise AssertionError(f"SHA256SUMS.txt içinde yinelenen/çelişkili kayıt: {fname}")
        sum_entries[fname] = digest

    if set(sum_entries.keys()) != set(expected_files):
        raise AssertionError(f"SHA256SUMS.txt dosya kümesi uyuşmuyor: beklenen={expected_files}, gelen={sorted(sum_entries.keys())}")
    for fname, expected_digest in sum_entries.items():
        fp = dist_dir / fname
        if not fp.is_file():
            raise AssertionError(f"Eksik teslim dosyası: {fname}")
        got = sha256_file(fp)
        if got != expected_digest:
            raise AssertionError(f"SHA-256 uyuşmuyor ({fname}): beklenen {expected_digest}, gelen {got}")

    with tempfile.TemporaryDirectory(prefix="pf-verify-all.", dir=choose_temp_root()) as td:
        td_p = pathlib.Path(td)

        # 1. .tar.gz yeniden aç ve doğrula
        tar_dir = td_p / "tar"
        tar_dir.mkdir()
        with tarfile.open(dist_dir / expected_files[0], "r:gz") as tf:
            tf.extractall(tar_dir)
        tar_top = tar_dir / f"pathfinder-{ver}-linux-x86_64"
        h_tar = check_elf_binaries("tar.gz", tar_top / "pathfinder", tar_top / "pf-ffmpeg", tar_top / "libmp3lame.so.0", max_glibc)
        check_docs_and_notices("tar.gz", tar_top, expect_appimage=False)
        check_privacy_tree("tar.gz", tar_top)

        # 2. AppImage yeniden aç (--appimage-extract) ve doğrula
        app_dir = td_p / "appimage"
        app_dir.mkdir()
        app_copy = app_dir / expected_files[1]
        shutil.copy2(dist_dir / expected_files[1], app_copy)
        app_copy.chmod(0o755)
        subprocess.check_call([str(app_copy), "--appimage-extract"], cwd=str(app_dir), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        sq = app_dir / "squashfs-root"
        h_app = check_elf_binaries("AppImage", sq / "usr/bin/pathfinder", sq / "usr/bin/pf-ffmpeg", sq / "usr/bin/libmp3lame.so.0", max_glibc)
        check_docs_and_notices("AppImage", sq / "usr/share/doc/pathfinder", expect_appimage=True)
        check_privacy_tree("AppImage", sq)

        # 3. .deb yeniden aç (dpkg-deb -x veya ar+tar) ve doğrula
        deb_dir = td_p / "deb"
        deb_dir.mkdir()
        deb_path = dist_dir / expected_files[2]
        if shutil.which("dpkg-deb"):
            subprocess.check_call(["dpkg-deb", "-x", str(deb_path), str(deb_dir)])
            ctrl = subprocess.check_output(["dpkg-deb", "-f", str(deb_path), "Version"], text=True).strip()
        else:
            # dpkg-deb olmayan ortamlarda (ör. CachyOS) ar + tar ile aç
            subprocess.check_call(["ar", "x", str(deb_path)], cwd=str(deb_dir))
            data_tar = next(deb_dir.glob("data.tar.*"))
            ctrl_tar = next(deb_dir.glob("control.tar.*"))
            subprocess.check_call(["tar", "-xf", str(data_tar), "-C", str(deb_dir)])
            ctrl_out = subprocess.check_output(["tar", "-xOf", str(ctrl_tar), "./control"], text=True)
            m_v = re.search(r"^Version:\s*(\S+)", ctrl_out, re.M)
            ctrl = m_v.group(1) if m_v else ""
        if ctrl != ver:
            raise AssertionError(f"[.deb] Version uyuşmuyor: {ctrl} != {ver}")
        link = deb_dir / "usr/bin/pathfinder"
        if not link.is_symlink() or os.readlink(link) != "../lib/pathfinder/pathfinder":
            raise AssertionError("[.deb] /usr/bin/pathfinder sembolik bağı beklenen değil")
        h_deb = check_elf_binaries("deb", deb_dir / "usr/lib/pathfinder/pathfinder", deb_dir / "usr/lib/pathfinder/pf-ffmpeg", deb_dir / "usr/lib/pathfinder/libmp3lame.so.0", max_glibc)
        check_docs_and_notices("deb", deb_dir / "usr/share/doc/pathfinder", expect_appimage=False)
        check_privacy_tree("deb", deb_dir)

        # Üç paketteki çalışma zamanı ikililerinin birebir aynı olduğunu kanıtla
        if not (h_tar == h_app == h_deb):
            raise AssertionError(f"Üç paketteki ikili özetleri uyuşmuyor!\ntar={h_tar}\napp={h_app}\ndeb={h_deb}")

        # 4. Bağımsız lisans arşivi
        lic_dir = td_p / "lic"
        lic_dir.mkdir()
        with tarfile.open(dist_dir / expected_files[3], "r:gz") as tf:
            tf.extractall(lic_dir)
        lic_top = lic_dir / f"pathfinder-{ver}-licenses"
        check_docs_and_notices("licenses.tar.gz", lic_top, expect_appimage=True)
        check_privacy_tree("licenses.tar.gz", lic_top)

        # 5. Karşılık kaynak arşivi
        check_corresponding_source(dist_dir / expected_files[4], ver)

    return {
        "version": ver,
        "binaries_sha256": h_tar,
        "archives_sha256": sum_entries,
        "sha256sums_file_sha256": sha256_file(sums_path),
    }


def run_negative_self_tests(dist_dir: pathlib.Path, max_glibc: str) -> None:
    """9 farklı kasıtlı bozukluk enjekte edip her birinin reddedildiğini kanıtlar."""
    tmp_root = choose_temp_root()
    ver = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]

    def make_copy(td: pathlib.Path) -> pathlib.Path:
        c = td / "copy"
        shutil.copytree(dist_dir, c)
        return c

    def expect_fail(name: str, mutator):
        with tempfile.TemporaryDirectory(prefix="pf-neg.", dir=tmp_root) as td:
            c = make_copy(pathlib.Path(td))
            mutator(c)
            try:
                verify_release_dir(c, max_glibc)
            except AssertionError as e:
                print(f"NEGATIVE PASS [{name}]: reddedildi -> {e}")
                return
            raise RuntimeError(f"NEGATIVE FAIL [{name}]: bozuk teslim reddedilmedi!")

    def repack_tar(tar_path: pathlib.Path, edit_fn):
        with tempfile.TemporaryDirectory(prefix="pf-repack.", dir=tmp_root) as td:
            td_p = pathlib.Path(td)
            with tarfile.open(tar_path, "r:gz") as tf:
                tf.extractall(td_p)
            edit_fn(td_p)
            root_item = next(td_p.iterdir())
            with tarfile.open(tar_path, "w:gz") as tf:
                tf.add(root_item, arcname=root_item.name)

    def refresh_sums(c: pathlib.Path):
        names = [
            f"pathfinder-{ver}-linux-x86_64.tar.gz",
            f"pathfinder-{ver}-linux-x86_64.AppImage",
            f"pathfinder_{ver}_amd64.deb",
            f"pathfinder-{ver}-linux-x86_64-licenses.tar.gz",
            f"pathfinder-{ver}-corresponding-source.tar.gz",
        ]
        lines = [f"{sha256_file(c / n)}  {n}" for n in names if (c / n).is_file()]
        (c / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")

    # 1. Eksik React Meta telifi
    def m1(c):
        p = c / f"pathfinder-{ver}-linux-x86_64.tar.gz"
        def ed(td):
            f = next((td / f"pathfinder-{ver}-linux-x86_64/licenses/app/frontend").glob("react-19*"))
            f.write_text("MIT License (stripped)", encoding="utf-8")
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("missing_react_meta_copyright", m1)

    # 2. Eksik IBM Plex Sans OFL 1.1
    def m2(c):
        p = c / f"pathfinder-{ver}-linux-x86_64.tar.gz"
        def ed(td):
            f = next((td / f"pathfinder-{ver}-linux-x86_64/licenses/app/frontend").glob("fontsource__ibm-plex-sans*"))
            f.write_text("OFL-1.1 placeholder", encoding="utf-8")
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("missing_ibm_plex_ofl", m2)

    # 3. Bozulmuş AppImage runtime LICENSE
    def m3(c):
        p = c / f"pathfinder-{ver}-linux-x86_64-licenses.tar.gz"
        def ed(td):
            f = td / f"pathfinder-{ver}-licenses/licenses/appimage/type2-runtime-20251108-LICENSE.txt"
            f.write_text("MIT License without probonopd copyright", encoding="utf-8")
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("tampered_appimage_runtime_license", m3)

    # 4. Eksik karşılık kaynak arşivi
    def m4(c):
        (c / f"pathfinder-{ver}-corresponding-source.tar.gz").unlink()
        refresh_sums(c)
    expect_fail("missing_corresponding_source_archive", m4)

    # 5. Karşılık kaynak içindeki bozuk MPL-2.0 .crate özeti
    def m5(c):
        p = c / f"pathfinder-{ver}-corresponding-source.tar.gz"
        def ed(td):
            f = next((td / f"pathfinder-{ver}-corresponding-source/mpl-crates").glob("*.crate"))
            f.write_bytes(b"corrupted crate bytes")
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("corrupted_mpl_crate_in_corresponding_source", m5)

    # 6. Çalıştırma izni kaldırılmış pf-ffmpeg
    def m6(c):
        p = c / f"pathfinder-{ver}-linux-x86_64.tar.gz"
        def ed(td):
            (td / f"pathfinder-{ver}-linux-x86_64/pf-ffmpeg").chmod(0o644)
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("non_executable_pf_ffmpeg", m6)

    # 7. Çelişkili/yinelenen SHA256SUMS.txt kaydı
    def m7(c):
        s = c / "SHA256SUMS.txt"
        txt = s.read_text(encoding="utf-8")
        first = txt.splitlines()[0]
        s.write_text(txt + first + "\n", encoding="utf-8")
    expect_fail("duplicate_sha256sums_entry", m7)

    # 8. Paket içine sızmış kişisel ev dizini yolu
    def m8(c):
        p = c / f"pathfinder-{ver}-linux-x86_64.tar.gz"
        def ed(td):
            (td / f"pathfinder-{ver}-linux-x86_64/LEAK.txt").write_text("built in /home/alice/work\n", encoding="utf-8")
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("leaked_personal_path_in_tarball", m8)

    # 9. İmkansız GLIBC üst sınırı (sınır aşımı reddi)
    with tempfile.TemporaryDirectory(prefix="pf-neg-glibc.", dir=tmp_root) as td:
        c = make_copy(pathlib.Path(td))
        try:
            verify_release_dir(c, "2.17")
        except AssertionError as e:
            print(f"NEGATIVE PASS [glibc_ceiling_exceeded]: reddedildi -> {e}")
        else:
            raise RuntimeError("NEGATIVE FAIL [glibc_ceiling_exceeded]: reddedilmedi!")


def main() -> int:
    ap = argparse.ArgumentParser()
    group = ap.add_mutually_exclusive_group(required=True)
    group.add_argument("--test-notices", type=pathlib.Path)
    group.add_argument("--dir", help="Paket ve SHA256SUMS.txt dizini")
    ap.add_argument("--max-glibc", default="2.35")
    ap.add_argument("--self-test-negative", action="store_true")
    args = ap.parse_args()

    if args.test_notices:
        test_notice_directory(args.test_notices)
        return 0
    dist = pathlib.Path(args.dir).resolve()
    res = verify_release_dir(dist, args.max_glibc)
    print("VERIFY_LINUX_PACKAGES: PASS")
    print(json.dumps(res, indent=2))
    if args.self_test_negative:
        run_negative_self_tests(dist, args.max_glibc)
        print("ALL_9_NEGATIVE_SELF_TESTS: PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
