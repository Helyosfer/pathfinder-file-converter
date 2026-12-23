#!/usr/bin/env python3
"""Üretilen 5 Linux x86_64 yayın arşivini ve SHA256SUMS.txt dosyasını sıfırdan
yeniden açarak sürüm, ELF/GLIBC, sembol, protokol, özgün lisans/telif,
AppImage runtime, karşılık kaynak arşivi ve gizlilik yönünden doğrular. Ayrıca
OpenH264 kapıları: paketlerde Cisco ikilisi ya da OpenH264 kodlayıcı kodu yok, pf-ffmpeg
yalnızca ara katmanı içeriyor ve ağsız, lisans paketi Cisco BINARY_LICENSE'ı içeriyor,
ana uygulamanın tek indirme adresi sabit Cisco adresi.

Kullanım:
  python3 scripts/verify-linux-packages.py --dir dist-linux [--max-glibc 2.35]
  python3 scripts/verify-linux-packages.py --dir dist-linux --self-test-negative
  python3 scripts/verify-linux-packages.py --self-test-gates [--ffmpeg F] [--app A]   (paketsiz)
  python3 scripts/verify-linux-packages.py --scan-cisco DİZİN...

İsteğe bağlı örnekler (depoya konmaz, yalnızca yolla verilir): PF_TEST_OPENH264 (Cisco'nun
resmi .so'su), PF_TEST_OLD_FFMPEG (statik OpenH264'lü eski pf-ffmpeg). Yoksa ilgili sınamalar
ATLANDI yazar.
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


# --- OpenH264 ve ağ kapıları (docs/OPENH264-ARCHITECTURE.md) ---------------------------------
# Paketlerde Cisco'nun OpenH264 ikilisi de, OpenH264 kodlayıcı kodu da bulunmaz. pf-ffmpeg yalnızca
# kendi ara katmanımızı (scripts/ffmpeg/openh264-shim) içerir; gerçek kütüphaneyi kullanıcı isterse
# uygulama, ayrı bir alt süreçte yalnızca aşağıdaki sabit adresten indirir.
CISCO_URL = "https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2"
CISCO_HOST = "ciscobinary.openh264.org"
CISCO_BZ2_SHA256 = "44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980"
CISCO_SO_SHA256 = "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3"
# Cisco'nun resmi 2.7.0 dosyaları: sha256 -> (ad, boyut). Boyut yalnızca hash'i ucuzlatmak için.
CISCO_KNOWN = {
    CISCO_BZ2_SHA256: ("libopenh264-2.7.0-linux64.8.so.bz2", 628667),
    CISCO_SO_SHA256: ("libopenh264-2.7.0-linux64.8.so", 1701040),
    "7073fda55e904ac515f787d9728c4bcf9965ec7c91c9f84eae3f260ef9b9b37c": ("openh264-2.7.0-win64.dll.bz2", 456237),
    "0ef5e7f3b38753b15c13afa0418d4d7805fa228e6adfd3e425bbf758cff1c288": ("openh264-2.7.0-win64.dll", 975352),
}
CISCO_SIZES = {size for _, size in CISCO_KNOWN.values()}
# Cisco ikili lisansı (src-tauri/licenses/openh264-BINARY_LICENSE.txt, değiştirilmemiş).
CISCO_BINARY_LICENSE_SHA256 = "bd9f363c5ea11ef723d0304cddacb5273c43c0e1194097c7a045d05273635418"
# OpenH264 kodlayıcısının iç dizgileri: gerçek (statik ya da Cisco) bir OpenH264 derlemesinde
# bulunur, ara katmanda bulunmaz. Eski statik pf-ffmpeg ve Cisco'nun .so/.dll'inde ölçüldü.
OPENH264_INTERNAL_MARKERS = [
    b"[OpenH264] this = 0x%p",
    b"CWelsH264SVCEncoder",
    b"WelsUninitEncoderExt",
    b"WelsInitStaticMemory",
    b"CWelsSliceEncodingTask",
    b"pWelsSvcRc",
]
# Ara katmanın izleri (scripts/ffmpeg/openh264-shim/pf_openh264.c).
OPENH264_SHIM_MARKERS = [b"pf-openh264: ", b"PF_OPENH264_FD", b"WelsGetCodecVersionEx"]
OPENH264_LIB_NAME_RX = re.compile(r"^(?:lib)?openh264[^/]*\.(?:so(?:\.[0-9]+)*|dll|dylib)(?:\.bz2)?$", re.I)
OPENH264_SONAME_RX = re.compile(r"^(?:lib)?openh264", re.I)
NESTED_ARCHIVE_SUFFIXES = (".tar.gz", ".tgz", ".tar.xz", ".tar.bz2", ".tar", ".crate")
# İndirilebilir ikili/arşiv gibi görünen adresler (ana uygulamada yalnızca CISCO_URL olabilir).
DOWNLOAD_URL_RX = re.compile(
    rb"https?://[A-Za-z0-9.\-]+(?::[0-9]+)?/[A-Za-z0-9._~/%+\-]*?"
    rb"\.(?:so(?:\.[0-9]+)*|dll|dylib|exe|msi|bz2|gz|xz|zst|zip|7z|tgz|deb|rpm|AppImage|dmg|pkg)(?![A-Za-z0-9])"
)


def elf_dynamic_info(data: bytes) -> tuple[str | None, list[str]] | None:
    """ELF dosyasının DT_SONAME ve DT_NEEDED değerleri (readelf'siz; arşiv içi dosyalar için de).
    ELF değilse ya da dinamik bölüm okunamıyorsa None."""
    import struct

    if len(data) < 64 or data[:4] != b"\x7fELF":
        return None
    try:
        is64 = data[4] == 2
        end = "<" if data[5] == 1 else ">"
        if is64:
            phoff, = struct.unpack_from(end + "Q", data, 0x20)
            phentsize, phnum = struct.unpack_from(end + "HH", data, 0x36)
        else:
            phoff, = struct.unpack_from(end + "I", data, 0x1C)
            phentsize, phnum = struct.unpack_from(end + "HH", data, 0x2A)
        loads, dyn = [], None
        for i in range(phnum):
            o = phoff + i * phentsize
            if is64:
                p_type, _flags, p_offset, p_vaddr, _pa, p_filesz = struct.unpack_from(end + "IIQQQQ", data, o)
            else:
                p_type, p_offset, p_vaddr, _pa, p_filesz = struct.unpack_from(end + "IIIII", data, o)
            if p_type == 1:
                loads.append((p_vaddr, p_offset, p_filesz))
            elif p_type == 2:
                dyn = (p_offset, p_filesz)
        if dyn is None:
            return (None, [])
        entsize, fmt = (16, end + "qQ") if is64 else (8, end + "iI")
        strtab, soname_off, needed_off = None, None, []
        for k in range(dyn[1] // entsize):
            tag, val = struct.unpack_from(fmt, data, dyn[0] + k * entsize)
            if tag == 0:
                break
            if tag == 1:
                needed_off.append(val)
            elif tag == 5:
                strtab = val
            elif tag == 14:
                soname_off = val
        if strtab is None:
            return (None, [])
        base = next((off + (strtab - va) for va, off, sz in loads if va <= strtab < va + sz), None)
        if base is None:
            return (None, [])

        def cstr(o: int) -> str:
            e = data.index(b"\0", base + o)
            return data[base + o:e].decode("utf-8", errors="replace")

        return (cstr(soname_off) if soname_off is not None else None, [cstr(o) for o in needed_off])
    except (struct.error, ValueError, IndexError):
        return None


def cisco_finding(name: str, data_head: bytes, size: int, read_all) -> str | None:
    """Tek bir dosya için Cisco OpenH264 bulgusu (yoksa None). read_all() tüm baytları verir;
    yalnızca gerektiğinde çağrılır."""
    if OPENH264_LIB_NAME_RX.match(name):
        return f"OpenH264 kütüphane adı: {name}"
    data = None
    if size in CISCO_SIZES:
        data = read_all()
        digest = hashlib.sha256(data).hexdigest()
        if digest in CISCO_KNOWN:
            return f"Cisco OpenH264 dosyası ({CISCO_KNOWN[digest][0]}, sha256 {digest[:16]}…)"
    is_elf = data_head[:4] == b"\x7fELF"
    is_pe = data_head[:2] == b"MZ"
    is_bz2 = data_head[:3] == b"BZh"
    if not (is_elf or is_pe or (is_bz2 and size <= 4 * 1024 * 1024)):
        return None
    if data is None:
        data = read_all()
    if is_bz2:
        import bz2

        try:
            inner = bz2.BZ2Decompressor().decompress(data, max_length=8 * 1024 * 1024)
        except (OSError, ValueError, EOFError):
            return None
        found = cisco_finding(name + "|bz2", inner[:64], len(inner), lambda: inner)
        return f"bz2 içinde {found}" if found else None
    if is_elf:
        info = elf_dynamic_info(data)
        if info and info[0] and OPENH264_SONAME_RX.match(info[0]):
            return f"SONAME {info[0]}"
    hits = [m.decode() for m in OPENH264_INTERNAL_MARKERS if m in data]
    if hits:
        return f"OpenH264 kodlayıcı kodu ({', '.join(hits[:3])})"
    return None


def scan_tar_for_cisco(label: str, rel: str, fileobj_or_path, depth: int = 0) -> None:
    mode = "r:*" if depth == 0 else "r|*"
    kw = {"name": str(fileobj_or_path)} if depth == 0 else {"fileobj": fileobj_or_path}
    try:
        tf = tarfile.open(mode=mode, **kw)
    except (tarfile.TarError, OSError):
        return
    with tf:
        for m in tf:
            if not m.isfile():
                continue
            mrel = f"{rel}!{m.name}"
            base = m.name.rsplit("/", 1)[-1]
            f = tf.extractfile(m)
            if f is None:
                continue
            head = f.read(64)
            cache: list[bytes] = []

            def read_all(f=f, head=head, cache=cache) -> bytes:
                if not cache:
                    cache.append(head + f.read())
                return cache[0]

            found = cisco_finding(base, head, m.size, read_all)
            if found:
                raise AssertionError(f"[{label}] Cisco OpenH264 ikilisi pakette: {mrel}: {found}")
            if depth < 1 and base.endswith(NESTED_ARCHIVE_SUFFIXES):
                import io

                scan_tar_for_cisco(label, mrel, io.BytesIO(read_all()), depth + 1)


def scan_tree_for_cisco(label: str, root: pathlib.Path, nested: bool = False) -> int:
    """Ağaçtaki hiçbir dosya Cisco OpenH264 ikilisi olmamalı ve içermemeli. nested=True ise
    içteki tar/crate arşivlerinin üyeleri de taranır. Taranan dosya sayısını döner."""
    n = 0
    for p in sorted(root.rglob("*")):
        if p.is_symlink() or not p.is_file():
            continue
        n += 1
        rel = p.relative_to(root).as_posix()
        with p.open("rb") as f:
            head = f.read(64)
        found = cisco_finding(p.name, head, p.stat().st_size, p.read_bytes)
        if found:
            raise AssertionError(f"[{label}] Cisco OpenH264 ikilisi pakette: {rel}: {found}")
        if nested and p.name.endswith(NESTED_ARCHIVE_SUFFIXES):
            scan_tar_for_cisco(label, rel, p)
    return n


def check_pf_ffmpeg_openh264(label: str, ff: pathlib.Path) -> None:
    """pf-ffmpeg: libopenh264'e dinamik bağlı değil, OpenH264 kodlayıcı kodu yok, ara katman var."""
    data = ff.read_bytes()
    info = elf_dynamic_info(data)
    if info is None:
        raise AssertionError(f"[{label}] pf-ffmpeg ELF dinamik bölümü okunamadı")
    bad = [n for n in info[1] if "openh264" in n.lower()]
    if bad:
        raise AssertionError(f"[{label}] pf-ffmpeg DT_NEEDED içinde OpenH264: {bad}")
    hits = [m.decode() for m in OPENH264_INTERNAL_MARKERS if m in data]
    if hits:
        raise AssertionError(f"[{label}] pf-ffmpeg OpenH264 kodlayıcı kodu içeriyor (statik OpenH264): {hits}")
    missing = [m.decode() for m in OPENH264_SHIM_MARKERS if m not in data]
    if missing:
        raise AssertionError(f"[{label}] pf-ffmpeg OpenH264 ara katman izi eksik: {missing}")


def check_ffmpeg_buildconf(label: str, text: str) -> None:
    """Yapılandırma satırı: ağ kapalı, yalnızca file/pipe, libopenh264 çözücüsü kapalı, LGPL."""
    flags = set(text.split())
    if "configuration:" not in flags:
        raise AssertionError(f"[{label}] buildconf biçimi beklenen değil")
    required = {
        "--disable-network",
        "--disable-protocols",
        "--disable-decoder=libopenh264",
        "--disable-gpl",
        "--disable-nonfree",
        "--disable-version3",
    }
    missing = sorted(required - flags)
    if missing:
        raise AssertionError(f"[{label}] buildconf eksik bayrak: {missing}")
    protos = [f for f in flags if f.startswith("--enable-protocol")]
    if protos not in (["--enable-protocol='file,pipe'"], ["--enable-protocol=file,pipe"]):
        raise AssertionError(f"[{label}] buildconf izin dışı protokol: {protos}")
    bad = sorted(
        f for f in flags
        if f.startswith(("--enable-network", "--enable-gpl", "--enable-nonfree", "--enable-version3"))
        or (f.startswith("--enable-decoder") and "openh264" in f)
    )
    if bad:
        raise AssertionError(f"[{label}] buildconf yasak bayrak: {bad}")


def check_app_download_urls(label: str, data: bytes) -> None:
    """Ana uygulama: indirme adresi tam olarak sabit Cisco adresi, iki manifest hash'i gömülü,
    openh264.org'a başka adres yok, başka indirilebilir ikili/arşiv adresi yok."""
    url = CISCO_URL.encode()
    if url not in data:
        raise AssertionError(f"[{label}] pathfinder sabit OpenH264 indirme adresini içermiyor: {CISCO_URL}")
    for h in (CISCO_BZ2_SHA256, CISCO_SO_SHA256):
        if h.encode() not in data:
            raise AssertionError(f"[{label}] pathfinder manifest SHA-256'sı eksik ya da değişmiş: {h[:16]}…")
    i = data.find(b"openh264.org")
    while i != -1:
        s = i - len(b"https://ciscobinary.")
        ok = (
            data.startswith(url, s)  # sabit adres
            or (data[i - 12:i] == b"ciscobinary." and data[i - 15:i - 12] != b"://"  # yalnızca host sabiti
                and data[i - 13:i - 12] not in (b".", b"/", b"@"))
            or data[i - 4:i] == b"www."  # BINARY_LICENSE metnindeki bilgi bağlantıları
        )
        if not ok:
            ctx = data[max(0, i - 40):i + 40].decode("ascii", errors="replace")
            raise AssertionError(f"[{label}] pathfinder içinde beklenmeyen openh264.org adresi: …{ctx}…")
        i = data.find(b"openh264.org", i + 1)
    for m in DOWNLOAD_URL_RX.finditer(data):
        if data.startswith(url, m.start()):
            continue
        raise AssertionError(f"[{label}] pathfinder içinde beklenmeyen indirme adresi: {m.group(0).decode('ascii', 'replace')}")


def check_openh264_and_network_notices(label: str, doc_root: pathlib.Path) -> None:
    """Lisans paketi: Cisco BINARY_LICENSE (isteğe bağlı bileşen bildirimi), OpenH264 başlıklarının
    BSD-2 lisansı ve ağ indirmesi için eklenen Rust paketlerinin özgün bildirimleri."""
    bl = doc_root / "licenses/openh264/openh264-BINARY_LICENSE.txt"
    if not bl.is_file() or sha256_file(bl) != CISCO_BINARY_LICENSE_SHA256:
        raise AssertionError(f"[{label}] Cisco OpenH264 BINARY_LICENSE metni eksik ya da değişmiş: licenses/openh264/openh264-BINARY_LICENSE.txt")
    bsd = doc_root / "licenses/ffmpeg/openh264-2.7.0-LICENSE"
    bsd_txt = bsd.read_text(encoding="utf-8", errors="ignore") if bsd.is_file() else ""
    if "Copyright (c) 2013, Cisco Systems" not in bsd_txt or "Redistributions in binary form must reproduce" not in bsd_txt:
        raise AssertionError(f"[{label}] OpenH264 başlıklarının BSD-2-Clause lisansı eksik: licenses/ffmpeg/openh264-2.7.0-LICENSE")
    inv = json.loads((doc_root / "licenses/inventory.json").read_text(encoding="utf-8"))
    by_name = {}
    for rec in inv["components"]:
        if rec.get("distribution_class") == "static_app_rust":
            by_name.setdefault(rec["name"], rec)
    required = {
        # ring: ISC (LICENSE-other-bits) + BoringSSL kökenli kod bildirimi (LICENSE-BoringSSL)
        "ring": ['*ring* uses an "ISC" license', "Permission to use, copy, modify, and/or distribute", "Licenses for support code"],
        "webpki-roots": ["Community Data License Agreement - Permissive - Version 2.0"],
        "libbz2-rs-sys": ["Julian R Seward", "libbzip2-rs"],
        "rustls": ["Permission to use, copy, modify, and/or distribute"],
        "ureq": ["Permission is hereby granted"],
    }
    for name, markers in required.items():
        rec = by_name.get(name)
        if rec is None:
            raise AssertionError(f"[{label}] inventory.json içinde {name} kaydı yok")
        txt = "\n".join(
            (doc_root / "licenses" / rel).read_text(encoding="utf-8", errors="ignore")
            for rel in rec.get("notice_files", [])
            if (doc_root / "licenses" / rel).is_file()
        )
        miss = [m for m in markers if m not in txt]
        if miss:
            raise AssertionError(f"[{label}] {name} özgün lisans bildirimi eksik: {miss}")
    opt = [r for r in inv["components"] if r.get("distribution_class") == "optional_user_download"]
    if [r.get("name") for r in opt] != ["openh264-cisco-binary"] or opt[0].get("packages") != []:
        raise AssertionError(f"[{label}] inventory.json isteğe bağlı Cisco bileşeni kaydı eksik ya da pakette görünüyor")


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


def check_elf_binaries(label: str, app: pathlib.Path, ff: pathlib.Path, lame: pathlib.Path, max_glibc: str, buildconf_file: pathlib.Path | None = None) -> dict[str, str]:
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
            check_app_download_urls(label, p.read_bytes())
        else:
            if name == "pf-ffmpeg":
                check_pf_ffmpeg_openh264(label, p)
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

    # Yapılandırma satırı (ikilinin kendisinden) ve pakete konan buildconf.txt ile birebir aynılığı
    conf = subprocess.check_output([str(ff), "-hide_banner", "-buildconf"], text=True)
    check_ffmpeg_buildconf(f"{label} pf-ffmpeg -buildconf", conf)
    if buildconf_file is not None:
        if not buildconf_file.is_file() or buildconf_file.read_text(encoding="utf-8").strip() != conf.strip():
            raise AssertionError(f"[{label}] licenses/ffmpeg/buildconf.txt pf-ffmpeg -buildconf çıktısıyla aynı değil")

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
        "licenses/openh264/openh264-BINARY_LICENSE.txt",
        "licenses/ffmpeg/openh264-2.7.0-LICENSE",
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

    # OpenH264: Cisco BINARY_LICENSE + başlıkların BSD-2 lisansı + ağ indirmesi için gelen Rust paketleri
    check_openh264_and_network_notices(label, doc_root)
    check_ffmpeg_buildconf(f"{label} buildconf.txt", (doc_root / "licenses/ffmpeg/buildconf.txt").read_text(encoding="utf-8"))
    offer = (doc_root / "SOURCE-OFFER.txt").read_text(encoding="utf-8", errors="ignore")
    if "OpenH264" not in offer or "not included" not in offer:
        raise AssertionError(f"[{label}] SOURCE-OFFER.txt Cisco OpenH264 ikilisinin pakette olmadığını belirtmiyor")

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
            "scripts/build-ffmpeg-windows.sh",
            "scripts/windows/Dockerfile",
            "scripts/ffmpeg/openh264-shim/pf_openh264.c",
            "licenses/openh264/openh264-BINARY_LICENSE.txt",
        ]:
            if not (top / req).is_file():
                raise AssertionError(f"[corresponding-source] eksik dosya: {req}")
        # pf-ffmpeg'e giren ara katmanın kaynağı bu depodakiyle aynı olmalı
        shim_src = ROOT / "scripts/ffmpeg/openh264-shim/pf_openh264.c"
        if sha256_file(top / "scripts/ffmpeg/openh264-shim/pf_openh264.c") != sha256_file(shim_src):
            raise AssertionError("[corresponding-source] OpenH264 ara katman kaynağı derlenenle aynı değil")
        # Windows ikililerini derleyen betikler de bu depodakiyle aynı olmalı (LGPL kaynağının parçası)
        for f in [ROOT / "scripts/build-ffmpeg-windows.sh", *(ROOT / "scripts/windows" / n for n in ("Dockerfile", "SOURCE-OFFER.txt", "check.ps1", "package.ps1"))]:
            rel = f.relative_to(ROOT)
            if not (top / rel).is_file() or sha256_file(top / rel) != sha256_file(f):
                raise AssertionError(f"[corresponding-source] Windows derleme betiği eksik ya da farklı: {rel}")
        # Lisans özeti FFmpeg'i yamasız göstermemeli
        if "Yamasız FFmpeg" in (top / "THIRD_PARTY_LICENSES.md").read_text(encoding="utf-8"):
            raise AssertionError("[corresponding-source] THIRD_PARTY_LICENSES.md FFmpeg'i yamasız gösteriyor")
        # FFmpeg'e uygulanan yamalar da öyle: eksik, fazla ya da değişmiş yama kaynağı geçersiz kılar
        patches = lambda d: {p.name: sha256_file(p) for p in (d / "scripts/ffmpeg/patches").glob("*")}
        if not patches(ROOT) or patches(top) != patches(ROOT):
            raise AssertionError("[corresponding-source] FFmpeg yamaları (scripts/ffmpeg/patches) derlenenle aynı değil")
        if sha256_file(top / "licenses/openh264/openh264-BINARY_LICENSE.txt") != CISCO_BINARY_LICENSE_SHA256:
            raise AssertionError("[corresponding-source] Cisco BINARY_LICENSE metni değişmiş")
        for doc in ("README-REBUILD.md", "SOURCE-OFFER.txt"):
            t = (top / doc).read_text(encoding="utf-8", errors="ignore")
            if "OpenH264" not in t or "not included" not in t:
                raise AssertionError(f"[corresponding-source] {doc} Cisco OpenH264 ikilisinin dahil olmadığını belirtmiyor")
        man = json.loads((top / "manifest.json").read_text(encoding="utf-8"))
        if man.get("pathfinder_version") != ver:
            raise AssertionError(f"[corresponding-source] manifest sürümü uyuşmuyor: {man.get('pathfinder_version')} != {ver}")
        if len(man.get("ffmpeg_and_lame_sources", [])) < 13:
            raise AssertionError("[corresponding-source] eksik ffmpeg/lame/araç kaynağı")
        # OpenH264 başlıkları bu kaynak arşivinden alınır: arşiv ve sabit SHA-256'sı burada olmalı
        oh = [e for e in man["ffmpeg_and_lame_sources"] if e.get("name") == "openh264"]
        ff_sh = (ROOT / "scripts/build-ffmpeg.sh").read_text(encoding="utf-8")
        m_oh = re.search(r'"openh264\|([^|]+)\|([^|]+)\|[^|]+\|([0-9a-f]{64})\|', ff_sh)
        if not oh or not m_oh or oh[0].get("file") != f"tarballs/{m_oh.group(2)}" or oh[0].get("sha256") != m_oh.group(3):
            raise AssertionError("[corresponding-source] OpenH264 kaynak arşivi (başlıklar) eksik ya da SHA-256'sı build-ffmpeg.sh ile uyuşmuyor")
        if "openh264" in json.dumps(man.get("appimage_runtime_sources", [])).lower():
            raise AssertionError("[corresponding-source] beklenmeyen OpenH264 girdisi")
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
        # Cisco ikilisi ne doğrudan ne de içteki kaynak/crate arşivlerinde bulunmamalı
        scan_tree_for_cisco("corresponding-source", top, nested=True)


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

    # Teslim dizininde paketlerin yanında da Cisco ikilisi olmamalı (ad, boyut+hash, ELF/PE içeriği)
    for extra in sorted(dist_dir.iterdir()):
        if extra.is_file() and not extra.is_symlink() and extra.name not in expected_files:
            with extra.open("rb") as f:
                head = f.read(64)
            found = cisco_finding(extra.name, head, extra.stat().st_size, extra.read_bytes)
            if found:
                raise AssertionError(f"[teslim dizini] Cisco OpenH264 ikilisi: {extra.name}: {found}")

    with tempfile.TemporaryDirectory(prefix="pf-verify-all.", dir=choose_temp_root()) as td:
        td_p = pathlib.Path(td)

        # 1. .tar.gz yeniden aç ve doğrula
        tar_dir = td_p / "tar"
        tar_dir.mkdir()
        with tarfile.open(dist_dir / expected_files[0], "r:gz") as tf:
            tf.extractall(tar_dir)
        tar_top = tar_dir / f"pathfinder-{ver}-linux-x86_64"
        h_tar = check_elf_binaries("tar.gz", tar_top / "pathfinder", tar_top / "pf-ffmpeg", tar_top / "libmp3lame.so.0", max_glibc, tar_top / "licenses/ffmpeg/buildconf.txt")
        check_docs_and_notices("tar.gz", tar_top, expect_appimage=False)
        check_privacy_tree("tar.gz", tar_top)
        scan_tree_for_cisco("tar.gz", tar_dir)

        # 2. AppImage yeniden aç (--appimage-extract) ve doğrula
        app_dir = td_p / "appimage"
        app_dir.mkdir()
        app_copy = app_dir / expected_files[1]
        shutil.copy2(dist_dir / expected_files[1], app_copy)
        app_copy.chmod(0o755)
        subprocess.check_call([str(app_copy), "--appimage-extract"], cwd=str(app_dir), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        sq = app_dir / "squashfs-root"
        h_app = check_elf_binaries("AppImage", sq / "usr/bin/pathfinder", sq / "usr/bin/pf-ffmpeg", sq / "usr/bin/libmp3lame.so.0", max_glibc, sq / "usr/share/doc/pathfinder/licenses/ffmpeg/buildconf.txt")
        check_docs_and_notices("AppImage", sq / "usr/share/doc/pathfinder", expect_appimage=True)
        check_privacy_tree("AppImage", sq)
        scan_tree_for_cisco("AppImage", sq)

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
        h_deb = check_elf_binaries("deb", deb_dir / "usr/lib/pathfinder/pathfinder", deb_dir / "usr/lib/pathfinder/pf-ffmpeg", deb_dir / "usr/lib/pathfinder/libmp3lame.so.0", max_glibc, deb_dir / "usr/share/doc/pathfinder/licenses/ffmpeg/buildconf.txt")
        check_docs_and_notices("deb", deb_dir / "usr/share/doc/pathfinder", expect_appimage=False)
        check_privacy_tree("deb", deb_dir)
        scan_tree_for_cisco("deb", deb_dir)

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
        scan_tree_for_cisco("licenses.tar.gz", lic_dir)

        # 5. Karşılık kaynak arşivi
        check_corresponding_source(dist_dir / expected_files[4], ver)

    return {
        "version": ver,
        "binaries_sha256": h_tar,
        "archives_sha256": sum_entries,
        "sha256sums_file_sha256": sha256_file(sums_path),
    }


def run_negative_self_tests(dist_dir: pathlib.Path, max_glibc: str) -> None:
    """Kasıtlı bozukluklar enjekte edip her birinin reddedildiğini kanıtlar: 9 genel örnek + OpenH264/ağ
    kapıları için paket düzeyinde örnekler (#10-#20). Reddedilen örnek sayısını döner."""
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

    # 5b. Karşılık kaynakta eksik Windows derleme betiği
    def m5b(c):
        p = c / f"pathfinder-{ver}-corresponding-source.tar.gz"
        def ed(td):
            (td / f"pathfinder-{ver}-corresponding-source/scripts/windows/Dockerfile").unlink()
        repack_tar(p, ed); refresh_sums(c)
    expect_fail("missing_windows_build_script_in_corresponding_source", m5b)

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
    count = 10

    # --- OpenH264 / ağ kapıları: paket düzeyinde bozuk örnekler ---
    def expect_fail_msg(name: str, mutator, must: str):
        """expect_fail gibi; ayrıca reddin doğru kapıdan geldiğini (ileti parçası) denetler."""
        nonlocal count
        with tempfile.TemporaryDirectory(prefix="pf-neg.", dir=tmp_root) as td:
            c = make_copy(pathlib.Path(td))
            if mutator(c, pathlib.Path(td)) is False:
                print(f"NEGATIVE ATLANDI [{name}]: örnek yok")
                return
            try:
                verify_release_dir(c, max_glibc)
            except AssertionError as e:
                if must not in str(e):
                    raise RuntimeError(f"NEGATIVE FAIL [{name}]: başka nedenle reddedildi: {e}")
                print(f"NEGATIVE PASS [{name}]: reddedildi -> {e}")
                count += 1
                return
            raise RuntimeError(f"NEGATIVE FAIL [{name}]: bozuk teslim reddedilmedi!")

    tar_name = f"pathfinder-{ver}-linux-x86_64.tar.gz"
    tar_top = f"pathfinder-{ver}-linux-x86_64"

    def in_tar(edit):
        def m(c, td):
            res = []
            repack_tar(c / tar_name, lambda t: res.append(edit(t / tar_top, td)))
            refresh_sums(c)
            return res[0] if res else None
        return m

    # 10. Pakete konmuş Cisco benzeri kütüphane (SONAME libopenh264.so.8, masum adla)
    def m10(top, td):
        stub = make_openh264_stub(td)
        shutil.copy2(stub, top / "plugin-h264.so")
    expect_fail_msg("bundled_openh264_soname_library", in_tar(m10), "SONAME libopenh264")

    # 11. Pakete konmuş gerçek Cisco .so (adı değiştirilmiş; yalnızca SHA-256 ile yakalanır)
    cisco = os.environ.get("PF_TEST_OPENH264")
    def m11(top, td):
        if not cisco or not pathlib.Path(cisco).is_file():
            return False
        shutil.copy2(cisco, top / "share" / "codec.dat")
    expect_fail_msg("bundled_real_cisco_so_renamed", in_tar(m11), "Cisco OpenH264 dosyası")

    # 12. Statik OpenH264 içeren eski pf-ffmpeg (PF_TEST_OLD_FFMPEG; depoya kopyalanmaz)
    old_ff = os.environ.get("PF_TEST_OLD_FFMPEG")
    def m12(top, td):
        if not old_ff or not pathlib.Path(old_ff).is_file():
            return False
        shutil.copy2(old_ff, top / "pf-ffmpeg")
    expect_fail_msg("pf_ffmpeg_static_openh264", in_tar(m12), "statik OpenH264")

    # 13. pf-ffmpeg'e DT_NEEDED libopenh264.so.8 eklenmiş
    def m13(top, td):
        make_needed_openh264(top / "pf-ffmpeg", td)
    expect_fail_msg("pf_ffmpeg_dt_needed_libopenh264", in_tar(m13), "DT_NEEDED içinde OpenH264")

    # 14. Lisans arşivinde Cisco BINARY_LICENSE metni yok
    def m14(c, td):
        p = c / f"pathfinder-{ver}-linux-x86_64-licenses.tar.gz"
        repack_tar(p, lambda t: (t / f"pathfinder-{ver}-licenses/licenses/openh264/openh264-BINARY_LICENSE.txt").unlink())
        refresh_sums(c)
    expect_fail_msg("missing_cisco_binary_license", m14, "openh264-BINARY_LICENSE.txt")

    # 15. Uygulamada beklenmeyen indirme adresi (ELF sonuna eklenmiş dizgi; ikili geçerli kalır)
    def m15(top, td):
        with (top / "pathfinder").open("ab") as f:
            f.write(b"\0https://downloads.example.net/libopenh264-2.7.0-linux64.8.so.bz2\0")
    expect_fail_msg("unexpected_download_url_in_app", in_tar(m15), "beklenmeyen indirme adresi")

    # 16. Sabit adresteki host değiştirilmiş (aynı uzunluk)
    def m16(top, td):
        app = top / "pathfinder"
        d = app.read_bytes()
        app.write_bytes(d.replace(CISCO_URL.encode(), CISCO_URL.replace("openh264.org", "openh264.net").encode()))
    expect_fail_msg("changed_download_host_in_app", in_tar(m16), "sabit OpenH264 indirme adresini içermiyor")

    # 17. Uygulamadaki manifest hash'i değiştirilmiş
    def m17(top, td):
        app = top / "pathfinder"
        d = app.read_bytes()
        app.write_bytes(d.replace(CISCO_BZ2_SHA256.encode(), ("0" * 64).encode()))
    expect_fail_msg("bogus_manifest_hash_in_app", in_tar(m17), "manifest SHA-256")

    # 18. buildconf.txt'de ağ yeniden açılmış (ikiliyle de uyuşmaz)
    def m18(top, td):
        b = top / "licenses/ffmpeg/buildconf.txt"
        b.write_text(b.read_text(encoding="utf-8").replace("--disable-network", "--enable-network"), encoding="utf-8")
    expect_fail_msg("network_reenabled_in_buildconf", in_tar(m18), "buildconf")

    # 19. Karşılık kaynakta ara katman kaynağı yok
    def m19(c, td):
        p = c / f"pathfinder-{ver}-corresponding-source.tar.gz"
        repack_tar(p, lambda t: (t / f"pathfinder-{ver}-corresponding-source/scripts/ffmpeg/openh264-shim/pf_openh264.c").unlink())
        refresh_sums(c)
    expect_fail_msg("missing_shim_source_in_corresponding_source", m19, "pf_openh264.c")

    def missing_patch(c, td):
        p = c / f"pathfinder-{ver}-corresponding-source.tar.gz"
        repack_tar(p, lambda t: next((t / f"pathfinder-{ver}-corresponding-source/scripts/ffmpeg/patches").glob("*.patch")).unlink())
        refresh_sums(c)
    expect_fail_msg("missing_ffmpeg_patch_in_corresponding_source", missing_patch, "FFmpeg yamaları")

    # 20. Teslim dizinine Cisco .so.bz2 adıyla dosya konmuş
    def m20(c, td):
        (c / "libopenh264-2.7.0-linux64.8.so.bz2").write_bytes(b"BZh9 not really")
    expect_fail_msg("cisco_bz2_beside_packages", m20, "OpenH264 kütüphane adı")

    return count


# --- Pakete gerek duymayan kapı öz-testleri ----------------------------------------------------
def make_openh264_stub(td: pathlib.Path) -> pathlib.Path:
    """SONAME'i libopenh264.so.8 olan küçük bir paylaşımlı kütüphane (Cisco kodu yok)."""
    d = td / "oh-stub"
    d.mkdir(exist_ok=True)
    lib = d / "libopenh264.so.8"
    if not lib.is_file():
        (d / "stub.c").write_text("int WelsCreateSVCEncoder(void **p) { *p = 0; return 1; }\n", encoding="utf-8")
        subprocess.check_call(["gcc", "-shared", "-fPIC", "-Wl,-soname,libopenh264.so.8", "-o", str(lib), str(d / "stub.c")])
    return lib


def make_needed_openh264(dst: pathlib.Path, td: pathlib.Path) -> None:
    """dst'yi DT_NEEDED libopenh264.so.8 içeren bir ELF ile değiştirir: patchelf varsa dst'nin
    kendisine eklenir, yoksa gcc ile küçük bir program bağlanır."""
    if shutil.which("patchelf") and dst.is_file():
        subprocess.check_call(["patchelf", "--add-needed", "libopenh264.so.8", str(dst)])
        return
    lib = make_openh264_stub(td)
    src = td / "oh-stub" / "main.c"
    src.write_text("int WelsCreateSVCEncoder(void **p);\nint main(void) { void *p; return WelsCreateSVCEncoder(&p); }\n", encoding="utf-8")
    subprocess.check_call(["gcc", "-o", str(dst), str(src), "-Wl,--no-as-needed", str(lib)])
    dst.chmod(0o755)


def run_gate_self_tests(ff: pathlib.Path | None, app: pathlib.Path | None, doc_root: pathlib.Path | None) -> int:
    """Yeni OpenH264/ağ kapılarını paket olmadan sınar: önce sağlam örnek geçmeli, sonra her bozuk
    örnek doğru iletiyle reddedilmeli. Örnek yoksa ATLANDI yazılır. Reddedilen örnek sayısını döner."""
    passed = 0
    skipped = []
    tmp_root = choose_temp_root()

    def reject(name: str, fn, must: str):
        nonlocal passed
        try:
            fn()
        except AssertionError as e:
            if must not in str(e):
                raise RuntimeError(f"GATE NEGATIVE FAIL [{name}]: başka nedenle reddedildi: {e}")
            print(f"GATE NEGATIVE PASS [{name}]: reddedildi -> {e}")
            passed += 1
            return
        raise RuntimeError(f"GATE NEGATIVE FAIL [{name}]: bozuk örnek kabul edildi!")

    def skip(name: str, why: str):
        skipped.append(name)
        print(f"GATE NEGATIVE ATLANDI [{name}]: {why}")

    old_ff = os.environ.get("PF_TEST_OLD_FFMPEG") or None
    cisco = os.environ.get("PF_TEST_OPENH264") or None
    old_ff_p = pathlib.Path(old_ff) if old_ff and pathlib.Path(old_ff).is_file() else None
    cisco_p = pathlib.Path(cisco) if cisco and pathlib.Path(cisco).is_file() else None

    with tempfile.TemporaryDirectory(prefix="pf-gates.", dir=tmp_root) as td_s:
        td = pathlib.Path(td_s)

        # A. pf-ffmpeg: ara katman var, OpenH264 kodu ve DT_NEEDED yok, yapılandırma doğru
        if ff is None:
            skip("pf_ffmpeg_*", "pf-ffmpeg yok (--ffmpeg)")
        else:
            check_pf_ffmpeg_openh264("good", ff)
            conf = subprocess.check_output([str(ff), "-hide_banner", "-buildconf"], text=True)
            check_ffmpeg_buildconf("good", conf)
            print(f"GATE POSITIVE PASS [pf_ffmpeg]: {ff.name} ara katmanlı, OpenH264 kodu yok, buildconf doğru")
            if old_ff_p:
                reject("pf_ffmpeg_static_openh264", lambda: check_pf_ffmpeg_openh264("old", old_ff_p), "statik OpenH264")
            else:
                skip("pf_ffmpeg_static_openh264", "PF_TEST_OLD_FFMPEG yok")
            needed = td / "pf-ffmpeg-needed"
            shutil.copy2(ff, needed)
            make_needed_openh264(needed, td)
            reject("pf_ffmpeg_dt_needed_libopenh264", lambda: check_pf_ffmpeg_openh264("needed", needed), "DT_NEEDED içinde OpenH264")
            no_shim = td / "pf-ffmpeg-noshim"
            no_shim.write_bytes(ff.read_bytes().replace(b"pf-openh264: ", b"xx-openh264: "))
            reject("pf_ffmpeg_without_shim", lambda: check_pf_ffmpeg_openh264("noshim", no_shim), "ara katman izi eksik")
            reject("buildconf_network_enabled",
                   lambda: check_ffmpeg_buildconf("net", conf.replace("--disable-network", "--enable-network")), "buildconf")
            reject("buildconf_extra_protocols",
                   lambda: check_ffmpeg_buildconf("proto", conf.replace("--enable-protocol='file,pipe'", "--enable-protocol='file,pipe,https,tcp'")), "izin dışı protokol")
            reject("buildconf_openh264_decoder_enabled",
                   lambda: check_ffmpeg_buildconf("dec", conf.replace("--disable-decoder=libopenh264", "--enable-decoder=libopenh264")), "buildconf")

        # B. Cisco ikilisi taraması (ad, SONAME, SHA-256, bz2 içi, iç arşiv, statik kod)
        good = td / "good-tree"
        good.mkdir()
        if ff is not None:
            shutil.copy2(ff, good / "pf-ffmpeg")
        if doc_root is not None:
            shutil.copytree(doc_root / "licenses", good / "licenses")
        n = scan_tree_for_cisco("good", good, nested=True)
        print(f"GATE POSITIVE PASS [cisco_scan]: {n} dosya temiz")

        def tree_with(name: str, writer):
            d = td / f"bad-{name}"
            d.mkdir()
            (d / "sub").mkdir()
            writer(d / "sub")
            return lambda: scan_tree_for_cisco(name, d, nested=True)

        stub = make_openh264_stub(td)
        reject("bundled_soname_library_renamed", tree_with("soname", lambda d: shutil.copy2(stub, d / "plugin.so")), "SONAME libopenh264")
        reject("bundled_cisco_named_bz2", tree_with("bz2name", lambda d: (d / "libopenh264-2.7.0-linux64.8.so.bz2").write_bytes(b"x")), "OpenH264 kütüphane adı")
        reject("bundled_cisco_named_dll", tree_with("dllname", lambda d: (d / "openh264-2.7.0-win64.dll").write_bytes(b"MZ")), "OpenH264 kütüphane adı")

        def nested_tar(d: pathlib.Path):
            with tarfile.open(d / "extra-src.tar.gz", "w:gz") as tf:
                tf.add(stub, arcname="extra/lib/libcodec.so")
        reject("cisco_like_library_inside_nested_tarball", tree_with("nested", nested_tar), "!extra/lib/libcodec.so")
        reject("pe_with_openh264_encoder_code",
               tree_with("pe", lambda d: (d / "codec.dll").write_bytes(b"MZ" + b"\0" * 62 + b"WelsCreateSVCEncoder\0[OpenH264] this = 0x%p\0")),
               "OpenH264 kodlayıcı kodu")
        if cisco_p:
            import bz2

            reject("real_cisco_so_renamed", tree_with("real", lambda d: shutil.copy2(cisco_p, d / "data.bin")), "Cisco OpenH264 dosyası")
            reject("real_cisco_so_bz2_renamed",
                   tree_with("realbz2", lambda d: (d / "blob.dat").write_bytes(bz2.compress(cisco_p.read_bytes(), compresslevel=1))), "bz2 içinde")
        else:
            skip("real_cisco_so_renamed", "PF_TEST_OPENH264 yok")
            skip("real_cisco_so_bz2_renamed", "PF_TEST_OPENH264 yok")
        if old_ff_p:
            reject("old_static_pf_ffmpeg_in_tree", tree_with("oldff", lambda d: shutil.copy2(old_ff_p, d / "pf-ffmpeg")), "OpenH264 kodlayıcı kodu")
        else:
            skip("old_static_pf_ffmpeg_in_tree", "PF_TEST_OLD_FFMPEG yok")

        # C. Lisans paketi: Cisco BINARY_LICENSE, OpenH264 BSD-2, ring/webpki-roots/libbz2-rs-sys/rustls/ureq
        if doc_root is None:
            skip("license_*", "lisans dizini yok")
        else:
            check_openh264_and_network_notices("good", doc_root)
            print("GATE POSITIVE PASS [licenses]: Cisco BINARY_LICENSE, OpenH264 BSD-2 ve ağ paketlerinin bildirimleri var")

            def doc_variant(name: str, edit):
                d = td / f"doc-{name}"
                shutil.copytree(doc_root / "licenses", d / "licenses")
                edit(d)
                return lambda: check_openh264_and_network_notices(name, d)

            reject("missing_cisco_binary_license",
                   doc_variant("nobl", lambda d: (d / "licenses/openh264/openh264-BINARY_LICENSE.txt").unlink()), "BINARY_LICENSE")
            reject("altered_cisco_binary_license",
                   doc_variant("altbl", lambda d: (d / "licenses/openh264/openh264-BINARY_LICENSE.txt").open("a").write("\n")), "BINARY_LICENSE")
            reject("missing_openh264_bsd_license",
                   doc_variant("nobsd", lambda d: (d / "licenses/ffmpeg/openh264-2.7.0-LICENSE").write_text("BSD", encoding="utf-8")), "BSD-2-Clause")

            def blank(crate: str):
                def ed(d: pathlib.Path):
                    inv = json.loads((d / "licenses/inventory.json").read_text(encoding="utf-8"))
                    rec = next(r for r in inv["components"] if r["name"] == crate and r["distribution_class"] == "static_app_rust")
                    for rel in rec["notice_files"]:
                        (d / "licenses" / rel).write_text("MIT", encoding="utf-8")
                return ed
            for crate in ("ring", "webpki-roots", "libbz2-rs-sys"):
                reject(f"missing_{crate}_notice", doc_variant(f"no-{crate}", blank(crate)), f"{crate} özgün lisans bildirimi eksik")

            def distributed(d: pathlib.Path):
                inv_p = d / "licenses/inventory.json"
                inv = json.loads(inv_p.read_text(encoding="utf-8"))
                for r in inv["components"]:
                    if r.get("distribution_class") == "optional_user_download":
                        r["packages"] = ["tar.gz"]
                inv_p.write_text(json.dumps(inv), encoding="utf-8")
            reject("cisco_component_listed_as_bundled", doc_variant("bundled", distributed), "isteğe bağlı Cisco bileşeni")

        # D. Ana uygulama: yalnızca sabit indirme adresi ve manifest hash'leri
        if app is None:
            skip("app_*", "pathfinder ikilisi yok (--app)")
        else:
            data = app.read_bytes()
            check_app_download_urls("good", data)
            print(f"GATE POSITIVE PASS [app_urls]: {app.name} yalnızca {CISCO_URL} adresini içeriyor")
            url = CISCO_URL.encode()
            reject("app_changed_download_host",
                   lambda: check_app_download_urls("host", data.replace(url, CISCO_URL.replace("ciscobinary.openh264.org", "ciscobinary.openh265.org").encode())),
                   "sabit OpenH264 indirme adresini içermiyor")
            reject("app_extra_download_url",
                   lambda: check_app_download_urls("extra", data + b"\0https://mirror.example.org/pkg/libopenh264.so.8.bz2\0"), "beklenmeyen indirme adresi")
            reject("app_extra_openh264_url",
                   lambda: check_app_download_urls("oh", data + b"\0http://ciscobinary.openh264.org/latest\0"), "beklenmeyen openh264.org adresi")
            reject("app_bogus_bz2_hash",
                   lambda: check_app_download_urls("bz2", data.replace(CISCO_BZ2_SHA256.encode(), b"f" * 64)), "manifest SHA-256")
            reject("app_bogus_so_hash",
                   lambda: check_app_download_urls("so", data.replace(CISCO_SO_SHA256.encode(), b"e" * 64)), "manifest SHA-256")
            del data

    print(f"GATE_SELF_TESTS: PASS ({passed} bozuk örnek reddedildi, {len(skipped)} atlandı: {', '.join(skipped) or '-'})")
    return passed


def main() -> int:
    ap = argparse.ArgumentParser()
    group = ap.add_mutually_exclusive_group(required=True)
    group.add_argument("--test-notices", type=pathlib.Path)
    group.add_argument("--dir", help="Paket ve SHA256SUMS.txt dizini")
    group.add_argument("--self-test-gates", action="store_true",
                       help="OpenH264/ağ kapılarını paket olmadan sına (--ffmpeg, --app, --licenses; "
                            "isteğe bağlı PF_TEST_OLD_FFMPEG, PF_TEST_OPENH264)")
    group.add_argument("--scan-cisco", nargs="+", type=pathlib.Path, metavar="DİZİN",
                       help="Dizinlerde (iç tar/crate arşivleri dahil) Cisco OpenH264 ikilisi ya da kodu ara; bulursa hata")
    ap.add_argument("--max-glibc", default="2.35")
    ap.add_argument("--self-test-negative", action="store_true")
    ap.add_argument("--ffmpeg", type=pathlib.Path, help="--self-test-gates: sınanacak pf-ffmpeg")
    ap.add_argument("--app", type=pathlib.Path, help="--self-test-gates: sınanacak pathfinder ikilisi")
    ap.add_argument("--licenses", type=pathlib.Path,
                    help="--self-test-gates: içinde licenses/ bulunan dizin (yoksa gen-licenses.py --collect-notices ile üretilir)")
    args = ap.parse_args()

    if args.test_notices:
        test_notice_directory(args.test_notices)
        return 0
    if args.scan_cisco:
        for d in args.scan_cisco:
            n = scan_tree_for_cisco(str(d), d.resolve(), nested=True)
            print(f"CISCO_SCAN: PASS {d} ({n} dosya)")
        return 0
    if args.self_test_gates:
        ff = args.ffmpeg
        if ff is None:
            for cand in (os.environ.get("PF_FFMPEG"), ROOT / "target/pf-ffmpeg/x86_64-unknown-linux-gnu/pf-ffmpeg"):
                if cand and pathlib.Path(cand).is_file():
                    ff = pathlib.Path(cand)
                    break
        # Uygulama ikilisi yalnızca açıkça verilirse sınanır (eski bir derleme yanlış sonuç vermesin).
        app = args.app
        with tempfile.TemporaryDirectory(prefix="pf-gate-doc.", dir=choose_temp_root()) as td:
            doc = args.licenses
            if doc is None:
                doc = pathlib.Path(td)
                subprocess.check_call([sys.executable, str(ROOT / "scripts/gen-licenses.py"), "--collect-notices", str(doc / "licenses")],
                                      stdout=subprocess.DEVNULL)
                if ff is not None and (ff.parent / "licenses").is_dir():
                    shutil.copytree(ff.parent / "licenses", doc / "licenses/ffmpeg")
            run_gate_self_tests(ff, app, doc)
        return 0
    dist = pathlib.Path(args.dir).resolve()
    res = verify_release_dir(dist, args.max_glibc)
    print("VERIFY_LINUX_PACKAGES: PASS")
    print(json.dumps(res, indent=2))
    if args.self_test_negative:
        n = run_negative_self_tests(dist, args.max_glibc)
        print(f"ALL_{n}_PACKAGE_NEGATIVE_SELF_TESTS: PASS")
        # Kapı öz-testleri paketin kendi ikilileri ve lisans dizini üzerinde
        with tempfile.TemporaryDirectory(prefix="pf-gate-pkg.", dir=choose_temp_root()) as td:
            td_p = pathlib.Path(td)
            ver = res["version"]
            with tarfile.open(dist / f"pathfinder-{ver}-linux-x86_64.tar.gz", "r:gz") as tf:
                tf.extractall(td_p)
            top = td_p / f"pathfinder-{ver}-linux-x86_64"
            run_gate_self_tests(top / "pf-ffmpeg", top / "pathfinder", top)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
