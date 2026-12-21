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
cargo test --workspace

step "npm test"
npm test

step "npm run build (tsc + vite)"
npm run build

if [ "$app" = 1 ]; then
  step "npm run app (hata ayıklama uygulaması, target/debug/pathfinder)"
  npm run app
fi

if [ "$audit" = 1 ]; then
  step "cargo audit"
  if command -v cargo-audit >/dev/null; then cargo audit; else echo "cargo-audit yok: cargo install cargo-audit --locked"; exit 1; fi
  step "npm audit"
  npm audit
fi

printf '\nHepsi geçti.\n'
