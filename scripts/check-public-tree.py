#!/usr/bin/env python3
"""Kamuya gidecek ağacın ve commit'lerin gizlilik denetimi (ağsız, salt okunur).

Kullanım:
  scripts/check-public-tree.py [AĞAÇ] [--commits ARALIK]   AĞAÇ'taki izlenen dosyaları tarar; ARALIK (ör.
                                                         origin/main..HEAD) commit'lerinin kimliğini denetler
  scripts/check-public-tree.py --self-test               sentetik sızıntılarla kendini sınar

Aranan (değer yazdırılmaz, yalnızca dosya, satır ve kategori):
  - anahtar ve belirteç biçimleri; özel anahtar blokları
  - özel ağ adresleri (10/8, 172.16/12, 192.168/16, 100.64/10)
  - kişisel dizin yolları (/home/<ad>, /Users/<ad>, C:\\Users\\<ad>; sentetik örnekler hariç) ve sunucuya
    özgü yollar (/srv/, /dev/shm/pf)
  - altyapı sözcükleri (tailscale, ntfy, rclone, gh-runner, homelab, self-hosted runner)
  - kişisel e-posta adresleri (noreply, example.* ve üçüncü taraf lisans metinleri hariç)
  - PNG/JPEG içinde EXIF, metin ya da XMP (konum/cihaz bilgisi taşıyabilir)
  - commit'lerde: yazar ve commit eden adresi GitHub noreply olmalı; yapay zekâ imza satırı olmamalı
İstisnalar `scripts/public-scan-allow.txt`'te (glob, kategori, gerekçe).
"""
import fnmatch
import ipaddress
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

TEXT_PATTERNS = [
    ("anahtar", re.compile(r"ghp_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[abpr]-[A-Za-z0-9-]{10,}")),
    ("ozel-anahtar", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
    ("kisisel-yol", re.compile(r"/home/(?!(?:alice|bob|user|example|demo|u)\b)[a-z_][a-z0-9_-]{1,31}\b|/Users/(?!(?:alice|example|user)\b)[A-Za-z][\w.-]+|[Cc]:\\\\?Users\\\\?(?!(?:alice|example|user)\b)\w+")),
    ("sunucu-yolu", re.compile(r"/srv/|/dev/shm/pf\b")),
    ("altyapi", re.compile(r"(?i)\b(?:tailscale|ntfy|rclone|gh-runner|homelab|self-hosted)\b")),
    ("ai-imza", re.compile(r"(?i)co-authored-by:|generated with \[?claude|anthropic\.com")),
]
EMAIL = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}")
IPV4 = re.compile(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?![\d.])")
PRIVATE_NETS = [ipaddress.ip_network(n) for n in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "100.64.0.0/10")]
FILE_TLD = re.compile(r"(?i)\.(?:png|jpe?g|svg|ico|webp|gif|json|md|rs|ts|tsx)$")
OK_EMAIL = re.compile(r"(?i)@(?:users\.noreply\.github\.com|example\.(?:com|org|net)|localhost)$")
# Üçüncü taraf lisans metinleri yazarlarının adreslerini içerir.
LICENSE_TEXT = ["THIRD_PARTY_LICENSES.md", "LICENSE-*", "scripts/licenses/**", "scripts/appimage/licenses/**",
                "src-tauri/licenses/**", "CODE_OF_CONDUCT.md"]


def glob_match(path, pattern):
    if pattern.endswith("/**"):
        return path.startswith(pattern[:-2])
    return fnmatch.fnmatchcase(path, pattern)


def load_allow(root):
    f = root / "scripts" / "public-scan-allow.txt"
    out = []
    if f.exists():
        for line in f.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            parts = line.split(None, 2)
            if len(parts) < 3:
                raise SystemExit(f"public-scan-allow.txt: gerekçesiz satır: {line!r}")
            out.append((parts[0], parts[1]))
    return out


def allowed(path, cat, allow):
    return any(glob_match(path, g) and (c == cat or c == "*") for g, c in allow)


def scan_text(path, text, allow):
    found = []
    for n, line in enumerate(text.splitlines(), 1):
        for cat, rx in TEXT_PATTERNS:
            if rx.search(line) and not allowed(path, cat, allow):
                found.append((path, n, cat))
        for m in IPV4.finditer(line):
            try:
                ip = ipaddress.ip_address(".".join(m.groups()))
            except ValueError:
                continue
            if any(ip in net for net in PRIVATE_NETS) and not allowed(path, "ozel-ag", allow):
                found.append((path, n, "ozel-ag"))
        if not any(glob_match(path, g) for g in LICENSE_TEXT):
            for m in EMAIL.finditer(line):
                addr = m.group(0)
                # URL'deki kullanıcı bilgisi (https://kullanici@host) ve dosya adları (ikon@2x.png) değil.
                if "://" in line[max(0, m.start() - 40):m.start()] or FILE_TLD.search(addr):
                    continue
                if not OK_EMAIL.search(addr) and not allowed(path, "eposta", allow):
                    found.append((path, n, "eposta"))
    return found


def image_metadata(data):
    """PNG/JPEG'de konum/cihaz taşıyabilecek bölüm var mı (kategori adı ya da None)."""
    if data.startswith(b"\x89PNG\r\n\x1a\n"):
        i = 8
        while i + 8 <= len(data):
            n = int.from_bytes(data[i:i + 4], "big")
            kind = data[i + 4:i + 8]
            if kind in (b"eXIf", b"tEXt", b"iTXt", b"zTXt"):
                return "resim-metadata"
            i += 12 + n
    elif data.startswith(b"\xff\xd8"):
        i = 2
        while i + 4 <= len(data) and data[i] == 0xFF:
            m = data[i + 1]
            if m in (0xDA, 0xD9):
                break
            if m in (0xE1, 0xED, 0xFE):
                return "resim-metadata"
            i += 2 + int.from_bytes(data[i + 2:i + 4], "big")
    return None


def tracked(root):
    r = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True, check=True)
    return [p for p in r.stdout.decode("utf-8", "surrogateescape").split("\0") if p]


def scan_tree(root):
    allow = load_allow(root)
    found = []
    for rel in tracked(root):
        p = root / rel
        if p.is_symlink() or not p.is_file():
            continue
        data = p.read_bytes()
        cat = image_metadata(data)
        if cat and not allowed(rel, cat, allow):
            found.append((rel, 0, cat))
        if b"\0" in data[:8192]:
            continue
        found += scan_text(rel, data.decode("utf-8", "replace"), allow)
    return found


def check_commits(root, rng):
    fmt = "%H%x1f%ae%x1f%ce%x1f%B%x1e"
    r = subprocess.run(["git", "-C", str(root), "log", f"--format={fmt}", rng], capture_output=True, check=True,
                       text=True)
    found = []
    for rec in filter(None, (x.strip("\n") for x in r.stdout.split("\x1e"))):
        h, ae, ce, body = rec.split("\x1f", 3)
        short = h[:12]
        for who, addr in (("yazar", ae), ("commit-eden", ce)):
            if not addr.endswith("@users.noreply.github.com"):
                found.append((f"commit {short}", 0, f"{who}-noreply-degil"))
        if TEXT_PATTERNS[-1][1].search(body) or re.search(r"(?i)\bclaude\b", body):
            found.append((f"commit {short}", 0, "ai-imza"))
    return found


def report(found):
    for path, line, cat in found:
        where = f"{path}:{line}" if line else path
        print(f"KAMU-TARAMA: {cat}: {where}")
    print(f"KAMU_TARAMA: {'PASS' if not found else 'FAIL'} ({len(found)} bulgu)")
    return 0 if not found else 1


def self_test():
    import tempfile
    canaries = {
        "a.md": "anahtar ghp_" + "A" * 30,
        "b.md": "-----BEGIN OPENSSH " + "PRIVATE KEY-----",
        "c.md": "sunucu 192.168.8.1 ve 100.101.102.103",
        "d.md": "yol /home/" + "gercekkisi/Belgeler",
        "e.md": "geçici /dev/shm/pf/is",
        "f.md": "uzak masaüstü tail" + "scale üzerinden",
        "g.md": "iletişim kisi" + "@posta.example-mail.com",
    }
    clean = {
        "ok.md": "Sürüm 10.1 ve 1.2.3.4; https://example.org; /home/alice/foto.jpg; noreply@users.noreply.github.com",
        "THIRD_PARTY_LICENSES.md": "Copyright yazar@upstream-project.org",
        "u.rs": '"https://user:pw@ciscobinary.openh264.org/x" ve "icons/128x128@2x.png"',
    }
    with tempfile.TemporaryDirectory() as t:
        root = pathlib.Path(t)
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        for name, text in {**canaries, **clean}.items():
            (root / name).write_text(text)
        png = b"\x89PNG\r\n\x1a\n" + (4).to_bytes(4, "big") + b"tEXt" + b"abcd" + b"\0" * 4
        (root / "r.png").write_bytes(png)
        subprocess.run(["git", "-C", str(root), "add", "-A"], check=True)
        got = {(p, c) for p, _, c in scan_tree(root)}
        want = {("a.md", "anahtar"), ("b.md", "ozel-anahtar"), ("c.md", "ozel-ag"), ("d.md", "kisisel-yol"),
                ("e.md", "sunucu-yolu"), ("f.md", "altyapi"), ("g.md", "eposta"), ("r.png", "resim-metadata")}
        missing = want - got
        extra = {x for x in got if x[0] in clean}
        assert not missing, f"yakalanmadı: {sorted(missing)}"
        assert not extra, f"yanlış alarm: {sorted(extra)}"
        env = {"GIT_AUTHOR_NAME": "x", "GIT_COMMITTER_NAME": "x",
               "GIT_AUTHOR_EMAIL": "kisi@posta.example-mail.com", "GIT_COMMITTER_EMAIL": "1+x@users.noreply.github.com",
               "PATH": "/usr/bin:/bin", "HOME": t}
        subprocess.run(["git", "-C", str(root), "commit", "-q", "-m", "x\n\nCo-Authored-By: y"], check=True, env=env)
        got = {c for _, _, c in check_commits(root, "HEAD")}
        assert got == {"yazar-noreply-degil", "ai-imza"}, got
    print(f"CHECK_PUBLIC_TREE_SELF_TEST: PASS ({len(want)} sentetik sızıntı yakalandı, 0 yanlış alarm)")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    rng = None
    if "--commits" in argv:
        i = argv.index("--commits")
        rng = argv[i + 1]
        argv = argv[:i] + argv[i + 2:]
    root = pathlib.Path(argv[0]).resolve() if argv else ROOT
    found = scan_tree(root)
    if rng:
        found += check_commits(root, rng)
    return report(found)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
