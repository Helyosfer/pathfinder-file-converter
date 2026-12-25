#!/usr/bin/env bash
# Bütün otomatik kontroller tek komutla: Rust testleri, clippy, biçim, ffmpeg yan ikilisi
# (testler PF_FFMPEG ile onu kullanır), arayüz testleri, tip denetimi + arayüz derlemesi. İsteğe bağlı: --app (uygulamayı derler), --audit
# (cargo audit + npm audit). Gerçek ~/.local/share/pathfinder dizinine dokunmaz.
set -euo pipefail
cd "$(dirname "$0")/.."

app=0; audit=0
for a in "$@"; do
  case "$a" in
    --app) app=1 ;;
    --audit) audit=1 ;;
    *) echo "kullanım: scripts/check.sh [--app] [--audit]" >&2; exit 2 ;;
  esac
done

step() { printf '\n== %s\n' "$1"; }

# Derleme araçları (yalnızca derleyen makinede; programı kullananlar kurmaz): AVIF çözücü
# rav1d x86'da assembly kısımları için nasm, libFLAC ve libopus cmake ister.
for tool in nasm cmake; do
  if ! command -v "$tool" >/dev/null; then
    echo "$tool bulunamadı. Kurmak için: sudo pacman -S $tool" >&2
    exit 1
  fi
done

step "üçüncü taraf lisans listesi (scripts/gen-licenses.py --check)"
python3 scripts/gen-licenses.py --check

step "cargo fmt --check"
cargo fmt --all -- --check

step "cargo clippy (uyarı = hata)"
cargo clippy --workspace --all-targets -- -D warnings

step "özgün üçüncü taraf lisans/telif toplama denetimi (scripts/gen-licenses.py --collect-notices)"
notice_tmp="$(mktemp -d)"
trap 'rm -rf "$notice_tmp"' EXIT
python3 scripts/gen-licenses.py --collect-notices "$notice_tmp"
test -s "$notice_tmp/app/INDEX.md"
ls "$notice_tmp"/app/frontend/react-*-LICENSE >/dev/null
ls "$notice_tmp"/app/frontend/fontsource__ibm-plex-sans-*-LICENSE >/dev/null
ls "$notice_tmp"/app/data/docx4j-*-NOTICE.txt "$notice_tmp"/app/data/apache-poi-*-NOTICE.txt >/dev/null
grep -q '^| `typst-layout` (modified by Pathfinder) ' "$notice_tmp/app/INDEX.md"
test -s "$notice_tmp/inventory.json"
python3 scripts/verify-linux-packages.py --test-notices "$notice_tmp"
test -s "$notice_tmp/appimage/type2-runtime-20251108-LICENSE.txt"
rm -rf "$notice_tmp"
trap - EXIT

step "ffmpeg yan ikilisi (scripts/build-ffmpeg.sh; önbellekteyse hemen döner)"
PF_FFMPEG="$(scripts/build-ffmpeg.sh)"
export PF_FFMPEG
echo "PF_FFMPEG=$PF_FFMPEG"

step "LAME paylaşımlı kütüphanesi (scripts/build-lame.sh; önbellekteyse hemen döner)"
PF_LAME="$(scripts/build-lame.sh)"
export PF_LAME
echo "PF_LAME=$PF_LAME"

step "cargo test"
# Koşullu testler (PF_TEST_OPENH264, PF_TEST_GPU) atladıklarını deftere yazar; libtest onları "ok" sayar.
# Özet test adı sayar (log satırı değil) ve tanımsız değişken için hiç atlama yoksa durur.
skip_ledger="$(mktemp -d)"
trap 'rm -rf "$skip_ledger"' EXIT
PF_SKIP_LEDGER="$skip_ledger" cargo test --workspace
step "koşullu testlerin özeti (scripts/test-skips.py)"
python3 scripts/test-skips.py "$skip_ledger" --expect PF_TEST_OPENH264 --expect PF_TEST_GPU
rm -rf "$skip_ledger"
trap - EXIT

step "betik öz-testleri (test yalıtımı, çevrimdışı arayüz testi, kamu taraması, iş akışları; ağsız)"
python3 scripts/test-video-worker.py --self-test
# Ekransız arayüz testi yalnızca özel depoda.
if [ -f scripts/test-ui-broadway.py ]; then python3 -I scripts/test-ui-broadway.py --self-test; fi
python3 -I scripts/check-public-tree.py --self-test
# Kamuya aktarım listesi yalnızca özel depoda.
if [ -f scripts/export-public.py ]; then python3 -I scripts/export-public.py --check; fi
python3 -I scripts/check-workflows.py --self-test
python3 -I scripts/check-workflows.py
python3 -I scripts/gen-sbom.py --self-test

step "npm test"
npm test

step "npm run build (tsc + vite)"
npm run build

if [ "$app" = 1 ]; then
  step "npm run app (hata ayıklama uygulaması, target/debug/pathfinder)"
  npm run app
fi

# OpenH264/ağ paket kapılarının öz-testleri (paketsiz, birkaç saniye): pf-ffmpeg'de OpenH264 kodu
# yok, ara katman var, ağ kapalı; Cisco ikilisi taraması; lisanslar; --app ile uygulamanın tek
# indirme adresi. Cisco ikilisi gerekmez: PF_TEST_OPENH264 / PF_TEST_OLD_FFMPEG yoksa ilgili
# sınamalar ATLANDI yazar.
step "OpenH264 ve ağ kapıları (scripts/verify-linux-packages.py --self-test-gates)"
gate_args=(--self-test-gates --ffmpeg "$PF_FFMPEG")
if [ "$app" = 1 ]; then gate_args+=(--app target/debug/pathfinder); fi
python3 scripts/verify-linux-packages.py "${gate_args[@]}"

if [ "$audit" = 1 ]; then
  step "cargo audit"
  if command -v cargo-audit >/dev/null; then cargo audit; else echo "cargo-audit yok: cargo install cargo-audit --locked"; exit 1; fi
  step "npm audit"
  npm audit
fi

printf '\nHepsi geçti.\n'
