#!/usr/bin/env python3
"""GitHub Actions iş akışlarının yerel güvenlik denetimi (ağsız; GitHub'a bağlanmaz, iş akışı çalıştırmaz).

Kural: kendi sunucumuzda (`self-hosted`) çalışan her iş yalnızca özel depoda ve yalnızca deponun kendi
dallarından gelen olaylarla çalışmalı. İş akışı bir gün herkese açık bir depoya taşınırsa ya da depo
açılırsa, başkasının çatalından açılan bir PR sunucuda kod çalıştıramamalı. Ayrıca her `uses:` bir commit
SHA'sına sabitlenmiş olmalı ve iş akışı yazma izni istememeli.

Kullanım: scripts/check-workflows.py [İŞ_AKIŞLARI_DİZİNİ]   (varsayılan .github/workflows; yoksa geçer)
          scripts/check-workflows.py --self-test
"""
import pathlib
import re
import sys

PRIVATE = "github.event.repository.private"
SAME_REPO = "github.event.pull_request.head.repo.full_name == github.repository"


def jobs(text):
    """`jobs:` altındaki her işin adı ve metni (YAML ayrıştırıcısı olmadan, girintiden)."""
    lines = text.splitlines()
    try:
        start = next(i for i, l in enumerate(lines) if l.rstrip() == "jobs:")
    except StopIteration:
        return []
    out, name, body = [], None, []
    for l in lines[start + 1:]:
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", l)
        if m:
            if name:
                out.append((name, "\n".join(body)))
            name, body = m.group(1), []
        elif l and not l.startswith(" ") and not l.startswith("#"):
            break
        elif name:
            body.append(l)
    if name:
        out.append((name, "\n".join(body)))
    return out


def check(path, text):
    found = []
    triggers_pr = re.search(r"^\s*pull_request(_target)?\s*:", text, re.M) is not None
    if re.search(r"^\s*pull_request_target\s*:", text, re.M):
        found.append(f"{path}: pull_request_target kullanılıyor")
    for name, body in jobs(text):
        if re.search(r"runs-on:.*self-hosted", body):
            cond = " ".join(re.findall(r"^\s{4}if:\s*(.+)$", body, re.M))
            if PRIVATE not in cond:
                found.append(f"{path}: {name}: self-hosted iş özel depo koşulu ({PRIVATE}) olmadan")
            if triggers_pr and SAME_REPO not in cond:
                found.append(f"{path}: {name}: self-hosted iş çatal PR'larını dışlamıyor")
    for m in re.finditer(r"uses:\s*([^\s#]+)", text):
        ref = m.group(1)
        if not ref.startswith("./") and not re.search(r"@[0-9a-f]{40}$", ref):
            found.append(f"{path}: SHA'ya sabitlenmemiş eylem: {ref}")
    if re.search(r"^\s*permissions:\s*write-all|:\s*write\s*$", text, re.M):
        found.append(f"{path}: yazma izni isteniyor")
    return found


SELF_HOSTED_BAD = """on:
  push:
  pull_request:
jobs:
  check:
    runs-on: [self-hosted, linux]
    steps:
      - uses: actions/checkout@v4
"""
SELF_HOSTED_OK = f"""on:
  push:
  pull_request:
permissions:
  contents: read
jobs:
  check:
    if: {PRIVATE} && (github.event_name != 'pull_request' || {SAME_REPO})
    runs-on: [self-hosted, linux]
    steps:
      - uses: actions/checkout@{'a' * 40} # v7
"""


def self_test():
    bad = check("kotu.yml", SELF_HOSTED_BAD)
    assert any("özel depo koşulu" in b for b in bad), bad
    assert any("çatal PR" in b for b in bad), bad
    assert any("sabitlenmemiş" in b for b in bad), bad
    assert check("iyi.yml", SELF_HOSTED_OK) == [], check("iyi.yml", SELF_HOSTED_OK)
    print("CHECK_WORKFLOWS_SELF_TEST: PASS")


def main(argv):
    if argv == ["--self-test"]:
        self_test()
        return 0
    d = pathlib.Path(argv[0] if argv else ".github/workflows")
    if not d.is_dir():
        print("CHECK_WORKFLOWS: PASS (iş akışı yok)")
        return 0
    found = []
    for f in sorted(d.glob("*.y*ml")):
        found += check(str(f), f.read_text(encoding="utf-8"))
    for x in found:
        print("İŞ-AKIŞI: " + x)
    print(f"CHECK_WORKFLOWS: {'PASS' if not found else 'FAIL'} ({len(found)} bulgu)")
    return 0 if not found else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
