#!/usr/bin/env bash
# Linux yayın paketlerini GitHub Actions'sız, temiz bir Ubuntu 22.04 kapsayıcısında üretir
# (glibc 2.35 tabanı; release-linux.yml'deki `package-linux` işinin yerel karşılığı).
#
# Kullanım: scripts/release-docker.sh <çıktı dizini>
#   - Çalışma ağacı temiz olmalı: paketler HEAD'in `git archive`'ından derlenir, böylece
#     kaynak, karşılık kaynak arşivi ve ikililer aynı işlemeye aittir.
#   - Çıktı dizini boş ya da yok olmalı; var olan paketlerin üzerine yazılmaz.
#   - Önbellek (cargo, rustup, npm, pf-ffmpeg indirmeleri): $PF_RELEASE_CACHE
#     (varsayılan target/release-docker-cache). Önbellek kaynağa karışmaz.
#   - Docker erişimi gerekir (sudo docker ya da docker grubu). DOCKER="sudo docker" verilebilir.
#
# Yol gizliliği: kapsayıcıda kaynak /src, CARGO_HOME /build/cache/cargo, HOME /root (rustup kayıtlı ev dizinini ister; /root da eşlenir).
# Rust ve C/C++ derlemelerine yol eşlemesi verilir (--remap-path-prefix, -ffile-prefix-map);
# ikiliye kullanıcı adı ya da makine yolu girmez. Paket gizlilik taraması bunu ayrıca denetler.
set -euo pipefail

NODE_VER=22.24.0
NODE_SHA=d97f6cf3dcda8aac8401ffc168b0e6b6debb387a10816752e40e4bc88de33fa2
RUST_VER=1.100.1
# rustup-init ikilisi: sabit sürüm ve SHA-256 (static.rust-lang.org'un .sha256 dosyasıyla aynı,
# 2026-12-21'de indirilen ikiliden yeniden hesaplanarak doğrulandı). Araç zinciri rustup'ın kendi
# imzalı/hash'li kanal bildirimiyle iner.
RUSTUP_VER=1.29.4
RUSTUP_SHA=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
# Taban imaj özetle sabit (etiket değil): ubuntu:22.04, 2026-12-14 yapımı. Yerelde bu özetle bulunmalı
# (--pull=never); yoksa bilerek çekilip özeti denetlenmeli.
IMAGE=ubuntu@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f
DOCKER=${DOCKER:-docker}

die() { printf 'HATA: %s\n' "$*" >&2; exit 1; }
[ $# -eq 1 ] || die "kullanım: $0 <çıktı dizini>"
ROOT="$(git rev-parse --show-toplevel)"
OUT="$(realpath -m "$1")"
CACHE="$(realpath -m "${PF_RELEASE_CACHE:-$ROOT/target/release-docker-cache}")"
[ -z "$(git -C "$ROOT" status --porcelain --untracked-files=no)" ] || die "çalışma ağacında işlenmemiş değişiklik var"
if [ -e "$OUT" ] && [ -n "$(ls -A "$OUT")" ]; then die "çıktı dizini boş değil: $OUT"; fi
COMMIT="$(git -C "$ROOT" rev-parse HEAD)"
TREE="$(git -C "$ROOT" rev-parse 'HEAD^{tree}')"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/pf-release.XXXXXX")"
trap 'rm -rf -- "$WORK"' EXIT
mkdir -p "$WORK/src" "$OUT" "$CACHE"
git -C "$ROOT" archive --format=tar HEAD | tar -x -C "$WORK/src"
printf '%s\n%s\n' "$COMMIT" "$TREE" >"$OUT/SOURCE-COMMIT.txt"

# İsteğe bağlı doğrulama örnekleri (paketlere girmez, salt okunur bağlanır): PF_TEST_OPENH264
# (Cisco'nun resmi .so'su) ve PF_TEST_OLD_FFMPEG (statik OpenH264'lü eski pf-ffmpeg). Verilmezse
# doğrulayıcının ilgili negatif sınamaları ATLANDI yazar.
FIXTURES=()
if [ -n "${PF_TEST_OPENH264:-}" ]; then
  FIXTURES+=(-v "$(realpath "$PF_TEST_OPENH264"):/fixtures/cisco-openh264.so:ro" -e PF_TEST_OPENH264=/fixtures/cisco-openh264.so)
fi
if [ -n "${PF_TEST_OLD_FFMPEG:-}" ]; then
  FIXTURES+=(-v "$(realpath "$PF_TEST_OLD_FFMPEG"):/fixtures/old-pf-ffmpeg:ro" -e PF_TEST_OLD_FFMPEG=/fixtures/old-pf-ffmpeg)
fi

$DOCKER run --rm --pull=never "${FIXTURES[@]}" \
  -v "$WORK/src:/src" -v "$CACHE:/build/cache" -v "$OUT:/out" -w /src \
  -e HOME=/root -e PYTHONDONTWRITEBYTECODE=1 -e NODE_VER="$NODE_VER" -e NODE_SHA="$NODE_SHA" -e RUST_VER="$RUST_VER" \
  -e RUSTUP_VER="$RUSTUP_VER" -e RUSTUP_SHA="$RUSTUP_SHA" -e IMAGE="$IMAGE" -e SOURCE_COMMIT="$COMMIT" \
  -e PF_RELEASE_TRACE="${PF_RELEASE_TRACE:-0}" -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
  "$IMAGE" bash -euo pipefail -c '
[ "${PF_RELEASE_TRACE:-0}" = 1 ] && set -x
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
apt-get update -q >/dev/null
apt-get install -y -q --no-install-recommends \
  build-essential pkg-config nasm cmake bzip2 xz-utils gpgv gnupg curl file patchelf ca-certificates \
  squashfs-tools desktop-file-utils dpkg-dev python3 git \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev >/dev/null
mkdir -p /build/cache/dl
# Node.js: sabit sürüm ve SHA-256.
if [ ! -x /build/cache/node/bin/node ] || [ "$(/build/cache/node/bin/node -v)" != "v$NODE_VER" ]; then
  f=/build/cache/dl/node-v$NODE_VER-linux-x64.tar.xz
  [ -f "$f" ] || curl -fsSL --proto =https -o "$f" "https://nodejs.org/dist/v$NODE_VER/node-v$NODE_VER-linux-x64.tar.xz"
  echo "$NODE_SHA  $f" | sha256sum -c - >/dev/null
  rm -rf /build/cache/node && mkdir -p /build/cache/node
  tar -xJf "$f" -C /build/cache/node --strip-components=1
fi
export PATH=/build/cache/node/bin:/build/cache/cargo/bin:$PATH
export CARGO_HOME=/build/cache/cargo RUSTUP_HOME=/build/cache/rustup npm_config_cache=/build/cache/npm
if [ ! -x /build/cache/cargo/bin/rustup ]; then
  f=/build/cache/dl/rustup-init-$RUSTUP_VER
  [ -f "$f" ] || curl -fsSL --proto =https -o "$f" "https://static.rust-lang.org/rustup/archive/$RUSTUP_VER/x86_64-unknown-linux-gnu/rustup-init"
  echo "$RUSTUP_SHA  $f" | sha256sum -c - >/dev/null
  chmod +x "$f"
  "$f" -y -q --no-modify-path --profile minimal --default-toolchain "$RUST_VER"
fi
rustup toolchain install --profile minimal "$RUST_VER" >/dev/null
rustup default "$RUST_VER" >/dev/null
export RUSTFLAGS="--remap-path-prefix=/src=/src --remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=/build=/build --remap-path-prefix=/root=/build"
export CFLAGS="-ffile-prefix-map=/src=/src -ffile-prefix-map=$CARGO_HOME=/cargo -ffile-prefix-map=/build=/build -ffile-prefix-map=/root=/build"
export CXXFLAGS="$CFLAGS"
# pf-ffmpeg kaynak arşivleri önbellekte kalsın (doğrulanmış, SHA-256 sabit).
mkdir -p /build/cache/pf-downloads target/pf-ffmpeg/cache
ln -sfn /build/cache/pf-downloads target/pf-ffmpeg/cache/downloads
npm ci --no-audit --no-fund >/dev/null
# Cargo.lock ile uyuşmayan bağımlılık çözümü derlemeyi durdurur (tauri build --locked geçirmez).
cargo fetch --locked >/dev/null
python3 scripts/gen-licenses.py --check
npm run release 2>&1 | tee /tmp/release-build.log
scripts/package-linux.sh --max-glibc 2.35 --out /out
python3 scripts/verify-linux-packages.py --dir /out --max-glibc 2.35 --self-test-negative
# Derleme ortamı kaydı ve SBOM (paket arşivlerinin yanında; SHA256SUMS.txt yalnızca beş arşivi kapsar).
mkdir -p /out/meta
{
  echo "source_commit $SOURCE_COMMIT"
  echo "image $IMAGE"
  echo "os $(. /etc/os-release && echo "$PRETTY_NAME")"
  echo "rustup $RUSTUP_VER $RUSTUP_SHA"
  rustc -V; cargo -V; echo "node $(node -v)"; echo "npm $(npm -v)"; python3 -V; gcc --version | head -1
  echo "--- pf-ffmpeg kaynak arşivleri: SHA-256 ve (yayımlanıyorsa) doğrulanan imza anahtarı"
  for ok in /build/cache/pf-downloads/*.ok; do
    printf "%s %s\n" "$(head -1 "$ok")" "$(grep -m1 "^imza " "$ok" || echo "imza-yayimlanmiyor")"
  done
  echo "--- apt paketleri (sürümler sabitlenmez, burada kaydedilir)"
  dpkg-query -W -f "\${Package} \${Version}\n" | sort
} > /out/meta/BUILD-ENV.txt
lic=$(ls /out/*-licenses.tar.gz)
ver=$(sed -n "s/^version = \"\(.*\)\"$/\1/p" Cargo.toml | head -1)
python3 scripts/gen-sbom.py --licenses "$lic" --commit "$SOURCE_COMMIT" --version "$ver" --out "/out/meta/pathfinder-$ver-sbom.cdx.json"
chown -R "$HOST_UID:$HOST_GID" /out /build/cache /src
'
printf 'Paketler: %s (işleme %s)\n' "$OUT" "$COMMIT"
