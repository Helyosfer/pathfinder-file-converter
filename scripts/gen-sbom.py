#!/usr/bin/env python3
"""Lisans envanterinden (licenses/inventory.json) CycloneDX 1.5 JSON SBOM üretir (ağsız).

Kullanım:
  scripts/gen-sbom.py --licenses <...-licenses.tar.gz> --commit <sha> --out <dosya.cdx.json>
  scripts/gen-sbom.py --inventory <inventory.json> --commit <sha> --out <dosya.cdx.json>
  scripts/gen-sbom.py --self-test

- Paketlere giren bileşenler (`static_app_rust`, `bundled_frontend`, `sidecar_pf_ffmpeg`, `dynamic_lame`,
  `appimage_runtime`) `scope: required` olarak, sistemden gelenler ve yalnızca derlemede kullanılanlar
  `scope: excluded` olarak yazılır.
- Kullanıcının isteğe bağlı olarak Cisco'dan indirdiği OpenH264 ikilisi pakette yoktur: `excluded` ve
  açıklamasında "dağıtılmaz" notuyla yer alır.
- Kaynak arşivinin SHA-256'sı biliniyorsa `hashes`'e, indirme adresi `externalReferences`'a yazılır.
- Değiştirilmiş paketlerde (`modified`) özgün paket `pedigree`'de durur; adres değiştirilmiş kaynağındır.
- Zaman damgası ve seri numarası kaynak commit'inden türetilir: aynı girdiden aynı çıktı.
"""
import argparse
import hashlib
import json
import pathlib
import sys
import tarfile
import uuid

APP = "pathfinder"
REQUIRED = {"static_app_rust", "bundled_frontend", "sidecar_pf_ffmpeg", "dynamic_lame", "appimage_runtime"}


def purl(c):
    name, ver, eco = c["name"], c.get("version") or "", c.get("ecosystem")
    if eco == "cargo":
        return f"pkg:cargo/{name}@{ver}"
    if eco == "npm":
        if name.startswith("@"):
            scope, n = name[1:].split("/", 1)
            return f"pkg:npm/%40{scope}/{n}@{ver}"
        return f"pkg:npm/{name}@{ver}"
    return f"pkg:generic/{name}@{ver}"


def component(c):
    cls = c.get("distribution_class", "")
    out = {
        "type": "library",
        "bom-ref": f"{c.get('ecosystem')}:{c['name']}@{c.get('version')}",
        "name": c["name"],
        "version": c.get("version") or "",
        "purl": purl(c),
        "scope": "required" if cls in REQUIRED else "excluded",
        "properties": [{"name": "pathfinder:distribution_class", "value": cls}],
    }
    lic = c.get("chosen_license") or c.get("license_expression")
    if lic:
        out["licenses"] = [{"expression": lic}]
    if c.get("source_sha256"):
        out["hashes"] = [{"alg": "SHA-256", "content": c["source_sha256"]}]
    refs = []
    if c.get("source_url"):
        refs.append({"type": "distribution", "url": c["source_url"]})
    if c.get("repository"):
        refs.append({"type": "vcs", "url": c["repository"]})
    if refs:
        out["externalReferences"] = refs
    if c.get("modified"):
        original = {k: out[k] for k in ("type", "name", "version", "purl")}
        original["externalReferences"] = [{"type": "distribution", "url": c["original_url"]}]
        out["pedigree"] = {"ancestors": [original],
                           "notes": f"Pathfinder'ın değiştirdiği kopya / modified copy: {c['modified']}"}
    if cls == "optional_user_download":
        out["description"] = ("Kullanıcının isteğiyle Cisco'dan indirilir; Pathfinder paketlerinde "
                              "dağıtılmaz / downloaded from Cisco on user request, not distributed")
    return out


def build(inv, commit, version):
    comps = sorted((component(c) for c in inv["components"]), key=lambda x: x["bom-ref"])
    serial = uuid.UUID(hashlib.sha256(f"{APP}-{version}-{commit}".encode()).hexdigest()[:32])
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{serial}",
        "version": 1,
        "metadata": {
            "component": {
                "type": "application",
                "bom-ref": f"{APP}@{version}",
                "name": APP,
                "version": version,
                "licenses": [{"expression": "MIT OR Apache-2.0"}],
                "properties": [{"name": "pathfinder:source_commit", "value": commit},
                               {"name": "pathfinder:target", "value": inv.get("target", "")}],
            },
        },
        "components": comps,
    }


def load_inventory(args):
    if args.inventory:
        return json.loads(pathlib.Path(args.inventory).read_text(encoding="utf-8"))
    with tarfile.open(args.licenses) as t:
        member = next(m for m in t.getmembers() if m.name.endswith("/licenses/inventory.json") and m.isfile())
        return json.load(t.extractfile(member))


def self_test():
    inv = {"target": "x86_64-unknown-linux-gnu", "components": [
        {"name": "serde", "version": "1.0.0", "ecosystem": "cargo", "distribution_class": "static_app_rust",
         "license_expression": "MIT OR Apache-2.0"},
        {"name": "@scope/pkg", "version": "2.0.0", "ecosystem": "npm", "distribution_class": "bundled_frontend",
         "license_expression": "MIT"},
        {"name": "ffmpeg", "version": "9.1", "ecosystem": "c-native", "distribution_class": "sidecar_pf_ffmpeg",
         "chosen_license": "LGPL-2.1-or-later", "source_url": "https://ffmpeg.org/x.tar.xz", "source_sha256": "ab" * 32},
        {"name": "openh264-cisco-binary", "version": "2.7.0", "ecosystem": "c-native",
         "distribution_class": "optional_user_download", "license_expression": "BSD-2-Clause"},
        {"name": "cc", "version": "1.0.0", "ecosystem": "cargo", "distribution_class": "build_or_dev_only"},
        {"name": "motor", "version": "3.0.0", "ecosystem": "cargo", "distribution_class": "static_app_rust",
         "source_url": "https://example.org/vendor/motor", "original_url": "https://example.org/motor.crate",
         "modified": "vendor/motor/PATHFINDER.md"},
    ]}
    a = build(inv, "0" * 40, "0.1.0")
    b = build(inv, "0" * 40, "0.1.0")
    assert a == b, "aynı girdi farklı SBOM"
    by = {c["name"]: c for c in a["components"]}
    assert by["serde"]["scope"] == "required" and by["serde"]["purl"] == "pkg:cargo/serde@1.0.0"
    assert by["@scope/pkg"]["purl"] == "pkg:npm/%40scope/pkg@2.0.0"
    assert by["ffmpeg"]["hashes"][0]["content"] == "ab" * 32
    assert by["openh264-cisco-binary"]["scope"] == "excluded" and "dağıtılmaz" in by["openh264-cisco-binary"]["description"]
    assert by["cc"]["scope"] == "excluded"
    assert by["motor"]["externalReferences"][0]["url"].endswith("vendor/motor") and "pedigree" not in by["serde"]
    assert by["motor"]["pedigree"]["ancestors"][0]["externalReferences"][0]["url"].endswith("motor.crate")
    assert "vendor/motor/PATHFINDER.md" in by["motor"]["pedigree"]["notes"]
    assert a["specVersion"] == "1.5" and a["metadata"]["component"]["version"] == "0.1.0"
    print("GEN_SBOM_SELF_TEST: PASS")


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        return 0
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    src = ap.add_mutually_exclusive_group(required=True)
    src.add_argument("--licenses")
    src.add_argument("--inventory")
    ap.add_argument("--commit", required=True)
    ap.add_argument("--version", default=None)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    inv = load_inventory(a)
    version = a.version
    if version is None:
        root = pathlib.Path(__file__).resolve().parent.parent
        import tomllib
        version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    bom = build(inv, a.commit, version)
    out = pathlib.Path(a.out)
    if out.exists():
        raise SystemExit(f"var olan dosyanın üzerine yazılmaz: {out}")
    out.write_text(json.dumps(bom, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    req = sum(1 for c in bom["components"] if c["scope"] == "required")
    print(f"SBOM: {out.name}: {len(bom['components'])} bileşen ({req} pakette, {len(bom['components']) - req} dışarıda)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
