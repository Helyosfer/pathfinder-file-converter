#!/usr/bin/env bash
# LAME 4.1'i (LGPL-2.0+) ayrı paylaşımlı kütüphane (`libmp3lame.so.0`) olarak kaynaktan,
# tekrarlanabilir biçimde derler. Ana `pathfinder` ikilisi LAME'i statik bağlamaz; çalışma
# zamanında yanındaki bu paylaşımlı kütüphaneyi yükler (LGPL uyumu + Temel kurulum desteği).
#
#   scripts/build-lame.sh                    derler (önbellekteyse hemen döner), yolu stdout'a yazar
#   scripts/build-lame.sh --install debug    ayrıca target/debug/libmp3lame.so.0 olarak kopyalar
#   scripts/build-lame.sh --install release  ayrıca target/release/libmp3lame.so.0 olarak kopyalar
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
case "$TARGET_DIR" in /*) ;; *) TARGET_DIR="$ROOT/$TARGET_DIR" ;; esac

install_profile=""
while [ $# -gt 0 ]; do
  case "$1" in
    --install)
      install_profile="${2:-}"
      case "$install_profile" in debug | release) ;; *) echo "--install debug|release" >&2; exit 2 ;; esac
      shift 2
      ;;
    *) echo "kullanım: scripts/build-lame.sh [--install debug|release]" >&2; exit 2 ;;
  esac
done

log() { printf '[pf-lame] %s\n' "$*" >&2; }
die() { printf '[pf-lame] HATA: %s\n' "$*" >&2; exit 1; }

VER="4.1"
FILE="lame-${VER}.tar.gz"
URL="https://downloads.sourceforge.net/project/lame/lame/${VER}/${FILE}"
SHA="9e429838b6f7d222c1c8b13aba22adf51a3dbb5e85ef835a1a9dc3d17967bb11"
RECIPE=1

if [ -n "${PF_TARGET:-}" ]; then
  TRIPLE="$PF_TARGET"
else
  command -v rustc >/dev/null || die "rustc bulunamadı"
  TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
fi
CROSS=""; HOST=()
case "$TRIPLE" in
  x86_64-unknown-linux-gnu) LIBNAME="libmp3lame.so.0" ;;
  # Linux'tan MinGW-w64 ile çapraz derleme (scripts/build-ffmpeg-windows.sh).
  x86_64-pc-windows-msvc) LIBNAME="libmp3lame.dll"; CROSS="x86_64-w64-mingw32-"; HOST=(--host=x86_64-w64-mingw32) ;;
  *) die "bu hedef henüz desteklenmiyor: $TRIPLE" ;;
esac

OUT="$TARGET_DIR/pf-lame/$TRIPLE"
LIB="$OUT/$LIBNAME"
CACHE="$TARGET_DIR/pf-lame/cache"
DL="$CACHE/downloads"
FFMPEG_DL="$TARGET_DIR/pf-ffmpeg/cache/downloads/$FILE"
WORK="$CACHE/$TRIPLE"
SRC="$WORK/src"
PREFIX="$WORK/prefix"
STAMP="$OUT/.stamp"
JOBS="$(nproc 2>/dev/null || echo 4)"

unset CFLAGS CXXFLAGS CPPFLAGS LDFLAGS LIBS PKG_CONFIG_PATH PKG_CONFIG_SYSROOT_DIR MAKEFLAGS MFLAGS
export LC_ALL=C SOURCE_DATE_EPOCH=0
HARDEN="-fstack-protector-strong -fstack-clash-protection"
[ -z "$CROSS" ] || HARDEN="-fstack-protector-strong"

cc_sig() { ("${CROSS}gcc" --version | head -1; nasm -v) | sha256sum | awk '{print $1}'; }
expected_stamp() { printf '%s|%s|%s|%s\n' "$RECIPE" "$VER" "$SHA" "$(cc_sig)"; }

install_copy() {
  [ -n "$install_profile" ] || return 0
  local dst="$TARGET_DIR/$install_profile/$LIBNAME"
  mkdir -p "$(dirname "$dst")"
  if [ ! -f "$dst" ] || ! cmp -s "$LIB" "$dst"; then
    cp -f "$LIB" "$dst"
    chmod 0755 "$dst"
    log "kopyalandı: $dst"
  fi
}

if [ -f "$LIB" ] && [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$(expected_stamp)" ]; then
  install_copy
  printf '%s\n' "$LIB"
  exit 0
fi

mkdir -p "$DL" "$OUT/licenses" "$WORK"
ARCHIVE="$DL/$FILE"
if [ ! -f "$ARCHIVE" ] && [ -n "${PF_DOWNLOADS_DIR:-}" ] && [ -f "$PF_DOWNLOADS_DIR/$FILE" ]; then
  cp -f "$PF_DOWNLOADS_DIR/$FILE" "$ARCHIVE"
fi
if [ ! -f "$ARCHIVE" ] && [ -f "$FFMPEG_DL" ]; then
  cp -f "$FFMPEG_DL" "$ARCHIVE"
fi
if [ ! -f "$ARCHIVE" ]; then
  if [ "${PF_OFFLINE:-0}" = "1" ]; then
    die "çevrimdışı kipte eksik kaynak arşivi: $FILE (PF_DOWNLOADS_DIR=${PF_DOWNLOADS_DIR:-tanımsız})"
  fi
  log "lame $VER indiriliyor: $URL"
  curl -fsSL --retry 3 --retry-delay 2 -o "$ARCHIVE.part" "$URL"
  mv -f "$ARCHIVE.part" "$ARCHIVE"
fi
got="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
[ "$got" = "$SHA" ] || die "lame $VER SHA-256 uyuşmuyor (beklenen $SHA, gelen $got)"
log "lame $VER: SHA-256 doğru"

t0="$(date +%s)"
rm -rf "$SRC" "$PREFIX"
mkdir -p "$SRC"
tar -xzf "$ARCHIVE" -C "$SRC"
cd "$SRC/lame-$VER"

MAKE_ARGS=()
if [ -n "$CROSS" ]; then
  # libgcc ve libssp DLL olarak bağlanmasın; yanında yalnızca bu DLL dağıtılır.
  # `-Wc,` yalnızca libtool'un anladığı bir önektir: configure'a değil make'e verilir.
  MAKE_ARGS=("LDFLAGS=-no-undefined -Wc,-static-libgcc -Wc,-static")
fi
./configure \
  --prefix="$PREFIX" "${HOST[@]}" \
  --enable-shared \
  --disable-static \
  --disable-frontend \
  --disable-decoder \
  --disable-rpath \
  --with-pic \
  CFLAGS="-O2 $HARDEN" >/dev/null

make -j"$JOBS" "${MAKE_ARGS[@]}" >/dev/null
make install "${MAKE_ARGS[@]}" >/dev/null

if [ -n "$CROSS" ]; then
  built="$PREFIX/bin/libmp3lame-0.dll"
else
  built="$(readlink -f "$PREFIX/lib/$LIBNAME")"
fi
[ -f "$built" ] || die "$LIBNAME üretilemedi"
cp -f "$built" "$LIB"
"${CROSS}strip" --strip-unneeded "$LIB" 2>/dev/null || true
chmod 0755 "$LIB"
if [ -n "$CROSS" ]; then
  bad="$("${CROSS}objdump" -p "$LIB" | sed -n 's/.*DLL Name: //p' | grep -viE '^(kernel32|msvcrt|user32|advapi32|ucrtbase|api-ms-win-[a-z0-9-]+)\.dll$' || true)"
  [ -z "$bad" ] || die "beklenmeyen DLL: $bad"
fi
cp -f "$SRC/lame-$VER/COPYING" "$OUT/licenses/lame-${VER}-COPYING"
expected_stamp >"$STAMP"

t1="$(date +%s)"
log "hazır: $LIB ($(du -h "$LIB" | cut -f1), $((t1 - t0)) sn)"
install_copy
printf '%s\n' "$LIB"
