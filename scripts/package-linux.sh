#!/usr/bin/env bash
# Linux x86_64 yayın paketlerini tek doğrulanmış release derlemesinden üretir:
#   1. pathfinder-<ver>-linux-x86_64.tar.gz
#   2. pathfinder-<ver>-linux-x86_64.AppImage
#   3. pathfinder_<ver>_amd64.deb
#   4. pathfinder-<ver>-linux-x86_64-licenses.tar.gz
#   5. pathfinder-<ver>-corresponding-source.tar.gz
#   + SHA256SUMS.txt (5 arşivin tümü; kendi adını içermez)
#
# Ön koşul: `npm run release` tamamlanmış olmalı (target/release/{pathfinder,pf-ffmpeg,libmp3lame.so.0}).
# Kullanım: scripts/package-linux.sh [--max-glibc 2.35] [--out dist-linux] [--skip-deb] [--skip-appimage]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MAX_GLIBC="2.35"
OUT_DIR="dist-linux"

while [ $# -gt 0 ]; do
  case "$1" in
    --max-glibc) MAX_GLIBC="${2:-}"; shift 2 ;;
    --out) OUT_DIR="${2:-}"; shift 2 ;;
    *) echo "kullanım: scripts/package-linux.sh [--max-glibc 2.35] [--out dist-linux]" >&2; exit 2 ;;
  esac
done

log() { printf '[pkg-linux] %s\n' "$*" >&2; }
die() { printf '[pkg-linux] HATA: %s\n' "$*" >&2; exit 1; }

# --- 1. Sürüm tutarlılığı denetimi ---
VER="$(node -p "require('./package.json').version")"
TAURI_VER="$(node -p "require('./src-tauri/tauri.conf.json').version")"
CARGO_VER="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)"
[ -n "$VER" ] || die "package.json sürümü okunamadı"
[ "$VER" = "$TAURI_VER" ] || die "sürüm uyuşmazlığı: package.json=$VER != tauri.conf.json=$TAURI_VER"
[ "$VER" = "$CARGO_VER" ] || die "sürüm uyuşmazlığı: package.json=$VER != Cargo.toml=$CARGO_VER"
log "Sürüm doğrulandı: $VER (package.json = tauri.conf.json = Cargo.toml)"

BIN_APP="target/release/pathfinder"
BIN_FF="target/release/pf-ffmpeg"
LIB_LAME="target/release/libmp3lame.so.0"
FF_OUT="target/pf-ffmpeg/x86_64-unknown-linux-gnu"
LAME_OUT="target/pf-lame/x86_64-unknown-linux-gnu"
FF_DL="target/pf-ffmpeg/cache/downloads"

for f in "$BIN_APP" "$BIN_FF" "$LIB_LAME" "$FF_OUT/buildconf.txt"; do
  [ -f "$f" ] || die "eksik derleme çıktısı: $f (önce 'npm run release' çalıştırın)"
done

for tool in readelf objdump nm desktop-file-validate dpkg-deb mksquashfs sha256sum tar curl python3; do
  command -v "$tool" >/dev/null || die "gerekli araç bulunamadı: $tool"
done

# --- 2. Sert ELF, GLIBC, sembol ve protokol kapıları ---
check_glibc() {
  local bin="$1"
  local max_seen
  max_seen="$(objdump -T "$bin" | grep -oE 'GLIBC_[0-9]+\.[0-9]+(\.[0-9]+)?' | sed 's/^GLIBC_//' | sort -Vu | tail -n 1 || true)"
  log "$(basename "$bin"): en yüksek GLIBC=${max_seen:-yok} (sınır <= $MAX_GLIBC)"
  if [ -n "$max_seen" ]; then
    local highest
    highest="$(printf '%s\n%s\n' "$MAX_GLIBC" "$max_seen" | sort -V | tail -n 1)"
    if [ "$highest" != "$MAX_GLIBC" ]; then
      die "$(basename "$bin") GLIBC_${max_seen} gerektiriyor; ilan edilen sınır GLIBC_${MAX_GLIBC} aşıldı!"
    fi
  fi
}

check_glibc "$BIN_APP"
check_glibc "$BIN_FF"
check_glibc "$LIB_LAME"

if readelf -d "$BIN_APP" | grep -qi lame; then
  die "pathfinder DT_NEEDED içinde lame bulundu"
fi
if objdump -T "$BIN_APP" | grep -qiE 'lame_|hip_'; then
  die "pathfinder dinamik sembol tablosunda lame_/hip_ sembolü bulundu"
fi
if nm -D "$BIN_APP" 2>/dev/null | grep -qiE '\b(lame_|hip_)'; then
  die "pathfinder nm -D çıktısında lame_/hip_ sembolü bulundu"
fi

ff_protos="$("$BIN_FF" -hide_banner -protocols | awk '
  /^Input:/ { mode=1; next }
  /^Output:/ { mode=1; next }
  mode && NF { gsub(/^[[:space:]]+/, ""); print }
' | sort -u)"
for p in $ff_protos; do
  case "$p" in
    file | pipe) ;;
    *) die "pf-ffmpeg izin dışı protokol içeriyor: $p" ;;
  esac
done
log "pf-ffmpeg protokolleri doğrulandı: $(echo "$ff_protos" | tr '\n' ' ')"

# OpenH264: pf-ffmpeg yalnızca kendi ara katmanımızı içerir (Cisco kodu yok, libopenh264'e bağlı
# değil); gerçek kütüphane paketlere hiç girmez (docs/OPENH264-ARCHITECTURE.md).
if readelf -d "$BIN_FF" | grep -qi openh264; then
  die "pf-ffmpeg DT_NEEDED içinde OpenH264 var"
fi
for marker in 'CWelsH264SVCEncoder' 'WelsUninitEncoderExt' '[OpenH264] this = 0x%p'; do
  if grep -aqF -- "$marker" "$BIN_FF"; then
    die "pf-ffmpeg OpenH264 kodlayıcı kodu içeriyor ($marker): ara katmanlı derleme bekleniyor"
  fi
done
grep -aqF 'pf-openh264: ' "$BIN_FF" || die "pf-ffmpeg OpenH264 ara katmanını içermiyor"
grep -qx -- '--disable-decoder=libopenh264' <(tr -s ' ' '\n' <"$FF_OUT/buildconf.txt") \
  || die "buildconf.txt: --disable-decoder=libopenh264 yok"

for side in "$BIN_FF" "$LIB_LAME"; do
  bad_needed="$(readelf -d "$side" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p' | grep -vE '^(libc\.so\.6|libm\.so\.6|libmvec\.so\.1|ld-linux-x86-64\.so\.2)$' || true)"
  if [ -n "$bad_needed" ]; then
    die "$(basename "$side") beklenmeyen dinamik kütüphaneye bağlı: $bad_needed"
  fi
done
log "Tüm ELF/GLIBC/sembol/protokol denetimleri geçti."

# --- 3. Özgün uygulama/arayüz/font/AppImage lisans bildirimlerini ve envanteri topla ---
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

mkdir -p "$OUT_DIR"
TAR_NAME="pathfinder-${VER}-linux-x86_64.tar.gz"
APPIMAGE_NAME="pathfinder-${VER}-linux-x86_64.AppImage"
DEB_NAME="pathfinder_${VER}_amd64.deb"
LIC_NAME="pathfinder-${VER}-linux-x86_64-licenses.tar.gz"
SRC_NAME="pathfinder-${VER}-corresponding-source.tar.gz"

rm -f "$OUT_DIR/$TAR_NAME" "$OUT_DIR/$APPIMAGE_NAME" "$OUT_DIR/$DEB_NAME" \
      "$OUT_DIR/$LIC_NAME" "$OUT_DIR/$SRC_NAME" "$OUT_DIR/SHA256SUMS.txt"

NOTICES_DIR="$WORK/collected-notices"
python3 scripts/gen-licenses.py --check
python3 scripts/gen-licenses.py --collect-notices "$NOTICES_DIR"

LAME_VER="$(sed -n 's/^VER="\([^"]*\)"/\1/p' scripts/build-lame.sh | head -1)"
LAME_SHA="$(sed -n 's/^SHA="\([0-9a-f]\{64\}\)"/\1/p' scripts/build-lame.sh | head -1)"
# "From <commit>" ile başlayanlar FFmpeg deposundan, ötekiler bizim eklerimiz.
FF_PATCHES="$(head -qn1 scripts/ffmpeg/patches/*.patch | grep -c '^From ')"
FF_OWN="$(head -qn1 scripts/ffmpeg/patches/*.patch | grep -vc '^From ')"
FF_VER="$(sed -n 's/.*"ffmpeg|\([^|]*\)|.*/\1/p' scripts/build-ffmpeg.sh | head -1)"
FF_SHA="$(sed -n 's/.*"ffmpeg|[^|]*|[^|]*|[^|]*|\([0-9a-f]\{64\}\)|.*/\1/p' scripts/build-ffmpeg.sh | head -1)"

RT_TAG="20251108"
RT_BIN_URL="https://github.com/AppImage/type2-runtime/releases/download/${RT_TAG}/runtime-x86_64"
RT_BIN_SHA="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
RT_SRC_URL="https://github.com/AppImage/type2-runtime/archive/refs/tags/${RT_TAG}.tar.gz"
RT_SRC_SHA="4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95"
FUSE_URL="https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz"
FUSE_SHA="70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0"
SQF_URL="https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz"
SQF_SHA="db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3"

APPIMAGE_CACHE="target/appimage-cache"
mkdir -p "$APPIMAGE_CACHE"

fetch_pinned() {
  local dst="$1" url="$2" sha="$3" label="$4"
  # Paketleme Cisco'nun OpenH264 ikilisini hiçbir zaman indirmez (kullanıcı uygulamadan indirir).
  case "$url" in *openh264.org*) die "paketleme OpenH264 ikilisi indirmemeli: $url" ;; esac
  if [ ! -f "$dst" ]; then
    log "$label indiriliyor..."
    curl -fsSL --retry 3 --retry-delay 2 -o "$dst.part" "$url"
    mv -f "$dst.part" "$dst"
  fi
  local got
  got="$(sha256sum "$dst" | awk '{print $1}')"
  [ "$got" = "$sha" ] || die "$label SHA-256 uyuşmuyor (beklenen $sha, gelen $got)"
}

RT_CACHE="$APPIMAGE_CACHE/runtime-x86_64-${RT_TAG}"
RT_SRC_ARCHIVE="$APPIMAGE_CACHE/type2-runtime-${RT_TAG}.tar.gz"
FUSE_ARCHIVE="$APPIMAGE_CACHE/fuse-3.15.0.tar.xz"
SQF_ARCHIVE="$APPIMAGE_CACHE/squashfuse-0.5.2.tar.gz"

fetch_pinned "$RT_CACHE" "$RT_BIN_URL" "$RT_BIN_SHA" "AppImage type2-runtime ${RT_TAG} binary"
fetch_pinned "$RT_SRC_ARCHIVE" "$RT_SRC_URL" "$RT_SRC_SHA" "AppImage type2-runtime ${RT_TAG} source"
fetch_pinned "$FUSE_ARCHIVE" "$FUSE_URL" "$FUSE_SHA" "libfuse 3.15.0 source"
fetch_pinned "$SQF_ARCHIVE" "$SQF_URL" "$SQF_SHA" "squashfuse 0.5.2 source"

cat >"$WORK/SOURCE-OFFER.txt" <<EOF
Pathfinder File Converter v${VER} — Corresponding Source & Redistribution Notice
================================================================================

Pathfinder source code is dual-licensed under MIT (LICENSE-MIT) or Apache-2.0
(LICENSE-APACHE).

Corresponding Source Distribution (Same Release Point)
------------------------------------------------------
This Linux x86_64 release provides the complete corresponding source bundle
alongside the binary packages as:

  ${SRC_NAME}

Planned release URL (once v${VER} is published):
  https://github.com/Helyosfer/pathfinder-file-converter/releases/download/v${VER}/${SRC_NAME}

This software uses code of FFmpeg (${FF_VER}) licensed under the LGPLv2.1 and
LAME (${LAME_VER}) licensed under the LGPLv2.0+. Their original source
archives, the FFmpeg patches we apply, build configuration (licenses/ffmpeg/buildconf.txt), reproducible
build scripts, GPG verification keys, AppImage type2-runtime ${RT_TAG} +
libfuse 3.15.0 (LGPL-2.1-only) + squashfuse 0.5.2 sources, and all 21 Linux
x86_64 runtime MPL-2.0 Rust crate archives are bundled in ${SRC_NAME}.

Bundled LGPL & MPL Components Summary
-------------------------------------
1. pf-ffmpeg (standalone sidecar executable, LGPL-2.1-or-later)
   - FFmpeg ${FF_VER} (SHA-256: ${FF_SHA}) with ${FF_PATCHES} fixes taken from the
     FFmpeg repository that are not in a release yet and ${FF_OWN} addition of our own
     (the drop_user_data filter, which removes camera records from copied video)
     (scripts/ffmpeg/patches in ${SRC_NAME}, listed in docs/ffmpeg.md).
   - Built with --disable-gpl --disable-nonfree --disable-version3
     --disable-network and only file/pipe protocols; the libopenh264 decoder
     is disabled (--disable-decoder=libopenh264).
   - Exact offline rebuild & relinking instructions: README-REBUILD.md inside
     ${SRC_NAME} (PF_OFFLINE=1 PF_DOWNLOADS_DIR=./tarballs scripts/build-ffmpeg.sh).
   - Users can replace pf-ffmpeg beside the pathfinder executable with their
     own compatible build.

2. libmp3lame.so.0 (dynamically loaded shared library via dlopen, LGPL-2.0-or-later)
   - LAME ${LAME_VER} (SHA-256: ${LAME_SHA}) — unmodified upstream source.
   - Loaded dynamically from beside pathfinder (or system library path); users
     can replace libmp3lame.so.0 with a modified compatible build without
     rebuilding pathfinder.
   - Exact offline rebuild: PF_OFFLINE=1 PF_DOWNLOADS_DIR=./tarballs scripts/build-lame.sh.

3. AppImage type2-runtime ${RT_TAG} (AppImage package only)
   - MIT (Copyright (c) 2004-23 probonopd) statically linked with musl 1.2.5 (MIT),
     libfuse 3.15.0 (LGPL-2.1-only, with upstream patches/libfuse/mount.c.diff),
     squashfuse 0.5.2 (BSD-2-Clause), zstd (BSD-3-Clause), zlib 1.4 (Zlib), and
     mimalloc (MIT).
   - Verbatim LICENSE and all 6 static library notices: licenses/appimage/.
   - Sources (type2-runtime ${RT_TAG}, fuse 3.15.0, squashfuse 0.5.2) and
     instructions to rebuild runtime-x86_64 with a modified libfuse and
     re-attach it to the extracted SquashFS image are in ${SRC_NAME}.

4. Optional OpenH264 component (Cisco binary is NOT included)
   - Cisco's OpenH264 binary is not included in any Pathfinder package and is
     never fetched by the packaging scripts. pf-ffmpeg contains no OpenH264
     code: only the OpenH264 2.7.0 C API headers (BSD-2-Clause,
     licenses/ffmpeg/openh264-2.7.0-LICENSE; taken from the unmodified
     openh264-2.7.0.tar.gz in ${SRC_NAME}) are compiled into Pathfinder's own
     loader, scripts/ffmpeg/openh264-shim/pf_openh264.c (MIT OR Apache-2.0).
   - If a user wants H.264 encoding with OpenH264, they obtain Cisco's official
     binary themselves, from Cisco, through the app (Settings). It is then
     covered by Cisco's license: licenses/openh264/openh264-BINARY_LICENSE.txt.
   - OpenH264 Video Codec provided by Cisco Systems, Inc.

5. Linux runtime MPL-2.0 Rust crates (21 crates, MPL-2.0 Section 3.2)
   - Unmodified upstream crates; exact versioned crates.io URLs are listed in
     THIRD_PARTY_LICENSES.md and the verified .crate archives are bundled in
     ${SRC_NAME} under mpl-crates/.

6. Third-Party Notices
   - Collected copyright, LICENSE, NOTICE, and OFL 1.1 texts (including
     React / Meta Platforms, IBM Plex Sans / SIL OFL 1.1, i18next, Tauri, and
     statically linked Rust crates) are located in licenses/app/ and indexed in
     licenses/app/INDEX.md and licenses/inventory.json.
EOF

make_desktop() {
  local exec_cmd="$1"
  local dst="$2"
  cat >"$dst" <<EOF
[Desktop Entry]
Type=Application
Name=Pathfinder
GenericName=File Converter
GenericName[tr]=Dosya Dönüştürücü
Comment=Convert images, PDFs, Office documents, audio, video, and subtitles locally
Comment[tr]=Görsel, PDF, Office belgesi, ses, video ve altyazı dosyalarını yerelde dönüştür
Exec=${exec_cmd}
Icon=pathfinder
Terminal=false
StartupWMClass=pathfinder
Categories=Utility;
Keywords=convert;converter;compress;merge;heic;avif;jxl;pdf;word;excel;powerpoint;docx;xlsx;pptx;odt;ods;epub;mp3;flac;mp4;video;subtitle;srt;vtt;ass;altyazı;dönüştür;küçült;birleştir;
EOF
  desktop-file-validate "$dst"
}

install_icons() {
  local base="$1"
  for sz in 16 22 24 32 48 64 128 256 512; do
    if [ -f "src-tauri/icons/${sz}x${sz}.png" ]; then
      install -Dm644 "src-tauri/icons/${sz}x${sz}.png" "$base/icons/hicolor/${sz}x${sz}/apps/pathfinder.png"
    fi
  done
  install -Dm644 "src-tauri/icons/icon.svg" "$base/icons/hicolor/scalable/apps/pathfinder.svg"
}

install_docs() {
  local doc_dir="$1"
  local include_appimage_lic="${2:-0}"
  mkdir -p "$doc_dir/licenses/ffmpeg" "$doc_dir/licenses/lame" "$doc_dir/licenses/app" "$doc_dir/licenses/openh264"
  install -m644 LICENSE-MIT LICENSE-APACHE THIRD_PARTY_LICENSES.md "$WORK/SOURCE-OFFER.txt" "$doc_dir/"
  install -m644 "$NOTICES_DIR/inventory.json" "$doc_dir/licenses/inventory.json"
  cp -a "$NOTICES_DIR/app/." "$doc_dir/licenses/app/"
  install -m644 "$FF_OUT/buildconf.txt" "$doc_dir/licenses/ffmpeg/buildconf.txt"
  cp -a "$FF_OUT/licenses/." "$doc_dir/licenses/ffmpeg/"
  cp -a "$LAME_OUT/licenses/." "$doc_dir/licenses/lame/"
  cp -a "$NOTICES_DIR/openh264/." "$doc_dir/licenses/openh264/"
  if [ "$include_appimage_lic" = "1" ]; then
    mkdir -p "$doc_dir/licenses/appimage"
    cp -a "$NOTICES_DIR/appimage/." "$doc_dir/licenses/appimage/"
  fi
}

# --- 4. Paket 1: Taşınabilir .tar.gz ---
TAR_STAGE="$WORK/tar/pathfinder-${VER}-linux-x86_64"
mkdir -p "$TAR_STAGE"
install -m755 "$BIN_APP" "$TAR_STAGE/pathfinder"
install -m755 "$BIN_FF" "$TAR_STAGE/pf-ffmpeg"
install -m755 "$LIB_LAME" "$TAR_STAGE/libmp3lame.so.0"
install_docs "$TAR_STAGE" 0
mkdir -p "$TAR_STAGE/share/applications"
make_desktop "pathfinder" "$TAR_STAGE/share/applications/pathfinder.desktop"
install_icons "$TAR_STAGE/share"
tar --sort=name --owner=0 --group=0 --numeric-owner -C "$WORK/tar" -czf "$OUT_DIR/$TAR_NAME" "pathfinder-${VER}-linux-x86_64"
log "Üretildi: $OUT_DIR/$TAR_NAME ($(du -h "$OUT_DIR/$TAR_NAME" | cut -f1))"

# --- 5. Paket 2: AppImage (AppImage/type2-runtime 20251108 + SquashFS) ---
APPDIR="$WORK/Pathfinder.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/doc/pathfinder"
install -m755 "$BIN_APP" "$APPDIR/usr/bin/pathfinder"
install -m755 "$BIN_FF" "$APPDIR/usr/bin/pf-ffmpeg"
install -m755 "$LIB_LAME" "$APPDIR/usr/bin/libmp3lame.so.0"
cat >"$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/pathfinder" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"
make_desktop "pathfinder" "$APPDIR/pathfinder.desktop"
cp -f "$APPDIR/pathfinder.desktop" "$APPDIR/usr/share/applications/pathfinder.desktop"
install -m644 "src-tauri/icons/256x256.png" "$APPDIR/pathfinder.png"
ln -s "pathfinder.png" "$APPDIR/.DirIcon"
install_icons "$APPDIR/usr/share"
install_docs "$APPDIR/usr/share/doc/pathfinder" 1

SQFS="$WORK/pathfinder.squashfs"
mksquashfs "$APPDIR" "$SQFS" -root-owned -noappend -comp zstd >/dev/null
cat "$RT_CACHE" "$SQFS" >"$OUT_DIR/$APPIMAGE_NAME"
chmod 0755 "$OUT_DIR/$APPIMAGE_NAME"
log "Üretildi: $OUT_DIR/$APPIMAGE_NAME ($(du -h "$OUT_DIR/$APPIMAGE_NAME" | cut -f1))"

# --- 6. Paket 3: Debian/Ubuntu .deb ---
DEBROOT="$WORK/deb"
mkdir -p "$DEBROOT/DEBIAN" \
         "$DEBROOT/usr/lib/pathfinder" \
         "$DEBROOT/usr/bin" \
         "$DEBROOT/usr/share/applications" \
         "$DEBROOT/usr/share/doc/pathfinder"

install -m755 "$BIN_APP" "$DEBROOT/usr/lib/pathfinder/pathfinder"
install -m755 "$BIN_FF" "$DEBROOT/usr/lib/pathfinder/pf-ffmpeg"
install -m755 "$LIB_LAME" "$DEBROOT/usr/lib/pathfinder/libmp3lame.so.0"
ln -s "../lib/pathfinder/pathfinder" "$DEBROOT/usr/bin/pathfinder"
make_desktop "/usr/bin/pathfinder" "$DEBROOT/usr/share/applications/pathfinder.desktop"
install_icons "$DEBROOT/usr/share"
install_docs "$DEBROOT/usr/share/doc/pathfinder" 0
cat >"$DEBROOT/usr/share/doc/pathfinder/copyright" <<EOF
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Pathfinder File Converter
Source: https://github.com/Helyosfer/pathfinder-file-converter

Files: *
Copyright: 2026 Pathfinder Contributors
License: MIT or Apache-2.0
 See /usr/share/doc/pathfinder/LICENSE-MIT and LICENSE-APACHE.
 Verbatim third-party copyright, LICENSE, NOTICE, OFL 1.1, and LGPL texts are
 in /usr/share/doc/pathfinder/THIRD_PARTY_LICENSES.md, SOURCE-OFFER.txt, and
 /usr/share/doc/pathfinder/licenses/ (indexed in licenses/app/INDEX.md and
 licenses/inventory.json).
EOF

INSTALLED_KB="$(du -sk "$DEBROOT/usr" | awk '{print $1}')"
cat >"$DEBROOT/DEBIAN/control" <<EOF
Package: pathfinder
Version: ${VER}
Section: utils
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_KB}
Maintainer: Helyosfer <339092459+Helyosfer@users.noreply.github.com>
Homepage: https://github.com/Helyosfer/pathfinder-file-converter
Depends: libc6 (>= ${MAX_GLIBC}), libwebkit2gtk-4.1-0, libgtk-3-0, libsoup-3.0-0, libdbus-1-3, libglib2.0-0, libcairo2, libgdk-pixbuf-2.0-0
Description: Local-first drag-and-drop file converter
 Pathfinder converts and compresses images (PNG, JPEG, WebP, AVIF, HEIC, JXL,
 SVG), PDFs, audio (MP3, WAV, FLAC, OGG, M4A), video (MP4, MOV, MKV, WebM, AVI,
 GIF), and subtitles (SRT, WebVTT, ASS). It turns Office and OpenDocument files
 (DOCX, XLSX, PPTX, ODT, ODS) into PDFs, Word and ODT files into e-books (EPUB),
 and merges or splits PDFs.
 Everything runs locally; your files stay on your computer. Cisco's optional
 OpenH264 component is not included; it is downloaded from Cisco only if you
 ask.
EOF

dpkg-deb --root-owner-group --build "$DEBROOT" "$OUT_DIR/$DEB_NAME" >/dev/null
log "Üretildi: $OUT_DIR/$DEB_NAME ($(du -h "$OUT_DIR/$DEB_NAME" | cut -f1))"

# --- 7. Paket 4: Bağımsız lisans/bildirim arşivi ---
LIC_STAGE="$WORK/lic/pathfinder-${VER}-licenses"
install_docs "$LIC_STAGE" 1
tar --sort=name --owner=0 --group=0 --numeric-owner -C "$WORK/lic" -czf "$OUT_DIR/$LIC_NAME" "pathfinder-${VER}-licenses"
log "Üretildi: $OUT_DIR/$LIC_NAME ($(du -h "$OUT_DIR/$LIC_NAME" | cut -f1))"

# --- 8. Paket 5: Tam karşılık kaynak paketi (pathfinder-<ver>-corresponding-source.tar.gz) ---
SRC_STAGE="$WORK/srcpkg/pathfinder-${VER}-corresponding-source"
mkdir -p "$SRC_STAGE/tarballs" "$SRC_STAGE/appimage-runtime" "$SRC_STAGE/mpl-crates" \
         "$SRC_STAGE/scripts/ffmpeg/keys" "$SRC_STAGE/scripts/ffmpeg/patches" "$SRC_STAGE/scripts/ffmpeg/openh264-shim" \
         "$SRC_STAGE/scripts/appimage/licenses" "$SRC_STAGE/licenses/openh264"

# 8a. pf-ffmpeg + LAME + derleme aracı kaynak arşivleri ve GPG imzaları
python3 - "$ROOT" "$FF_DL" "$SRC_STAGE/tarballs" "$SRC_STAGE/appimage-runtime" \
           "$APPIMAGE_CACHE" "$SRC_STAGE/mpl-crates" "$SRC_STAGE/manifest.json" "$VER" <<'PY'
import hashlib, json, os, pathlib, re, shutil, subprocess, sys

root = pathlib.Path(sys.argv[1])
ff_dl = pathlib.Path(sys.argv[2])
tar_out = pathlib.Path(sys.argv[3])
ai_out = pathlib.Path(sys.argv[4])
ai_cache = pathlib.Path(sys.argv[5])
mpl_out = pathlib.Path(sys.argv[6])
manifest_path = pathlib.Path(sys.argv[7])
ver = sys.argv[8]

def sha256(p: pathlib.Path) -> str:
    return hashlib.sha256(p.read_bytes()).hexdigest()

# 1. pf-ffmpeg & LAME tarballs + signatures
ff_sh = (root / "scripts/build-ffmpeg.sh").read_text(encoding="utf-8")
ff_entries = []
for m in re.finditer(r'"([a-z0-9]+)\|([^|]+)\|([^|]+)\|([^|]+)\|([0-9a-f]{64})\|([^"]+)"', ff_sh):
    name, cver, fname, url, expected_sha, key = m.groups()
    src = ff_dl / fname
    if not src.is_file():
        raise SystemExit(f"HATA: karşılık kaynak arşivi önbellekte yok: {src}")
    got = sha256(src)
    if got != expected_sha:
        raise SystemExit(f"HATA: {fname} SHA-256 uyuşmuyor ({got} != {expected_sha})")
    shutil.copy2(src, tar_out / fname)
    sig_file = None
    if key != "-":
        ext = "sig" if name == "libdrm" else "asc"
        s_src = ff_dl / f"{fname}.{ext}"
        if not s_src.is_file():
            raise SystemExit(f"HATA: imza dosyası önbellekte yok: {s_src}")
        shutil.copy2(s_src, tar_out / f"{fname}.{ext}")
        sig_file = f"tarballs/{fname}.{ext}"
    ff_entries.append({
        "name": name,
        "version": cver,
        "file": f"tarballs/{fname}",
        "signature_file": sig_file,
        "gpg_key": None if key == "-" else f"scripts/ffmpeg/keys/{key}.asc",
        "upstream_url": url,
        "sha256": got,
        "modifications": "none",
    })

# 2. AppImage type2-runtime + libfuse + squashfuse
ai_specs = [
    ("type2-runtime", "20251108", "type2-runtime-20251108.tar.gz",
     "https://github.com/AppImage/type2-runtime/archive/refs/tags/20251108.tar.gz",
     "4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95", "MIT"),
    ("libfuse", "3.15.0", "fuse-3.15.0.tar.xz",
     "https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz",
     "70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0", "LGPL-2.1-only (patched upstream by type2-runtime patches/libfuse/mount.c.diff)"),
    ("squashfuse", "0.5.2", "squashfuse-0.5.2.tar.gz",
     "https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz",
     "db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3", "BSD-2-Clause"),
]
ai_entries = []
for name, cver, fname, url, expected_sha, lic in ai_specs:
    src = ai_cache / fname
    if not src.is_file():
        raise SystemExit(f"HATA: AppImage kaynak arşivi yok: {src}")
    got = sha256(src)
    if got != expected_sha:
        raise SystemExit(f"HATA: {fname} SHA-256 uyuşmuyor")
    shutil.copy2(src, ai_out / fname)
    ai_entries.append({
        "name": name,
        "version": cver,
        "license": lic,
        "file": f"appimage-runtime/{fname}",
        "upstream_url": url,
        "sha256": got,
    })

# 3. 21 Linux x86_64 runtime MPL-2.0 Rust crates from Cargo cache verified against Cargo.lock
sys.path.insert(0, str(root / "scripts"))
import importlib.util
spec = importlib.util.spec_from_file_location("gl", root / "scripts/gen-licenses.py")
gl = importlib.util.module_from_spec(spec); spec.loader.exec_module(gl)
static_rust, _ = gl.collect_cargo_classified()
mpl_crates = [r for r in static_rust if r["is_mpl"]]

lock_txt = (root / "Cargo.lock").read_text(encoding="utf-8")
lock_sums = {}
for blk in lock_txt.split("[[package]]")[1:]:
    mn = re.search(r'^name = "([^"]+)"', blk, re.M)
    mv = re.search(r'^version = "([^"]+)"', blk, re.M)
    mc = re.search(r'^checksum = "([0-9a-f]{64})"', blk, re.M)
    if mn and mv and mc:
        lock_sums[(mn.group(1), mv.group(1))] = mc.group(1)

cargo_home = pathlib.Path(os.environ.get("CARGO_HOME", pathlib.Path.home() / ".cargo"))
cache_dirs = list((cargo_home / "registry/cache").glob("*"))
if not any(any(c.glob("*.crate")) for c in cache_dirs if c.is_dir()):
    subprocess.check_call(["cargo", "fetch", "--locked"], cwd=str(root))
    cache_dirs = list((cargo_home / "registry/cache").glob("*"))
mpl_entries = []
for r in mpl_crates:
    fname = f"{r['name']}-{r['version']}.crate"
    expected_sha = lock_sums[(r["name"], r["version"])]
    src = next((c / fname for c in cache_dirs if (c / fname).is_file()), None)
    if src is None:
        dl_dst = mpl_out / fname
        url = f"https://static.crates.io/crates/{r['name']}/{fname}"
        subprocess.check_call(["curl", "-fsSL", "--retry", "3", "--retry-delay", "2", "-o", str(dl_dst), url])
        src = dl_dst
    got = sha256(src)
    if got != expected_sha:
        raise SystemExit(f"HATA: {fname} Cargo.lock SHA-256 ile uyuşmuyor")
    if src.resolve() != (mpl_out / fname).resolve():
        shutil.copy2(src, mpl_out / fname)
    mpl_entries.append({
        "name": r["name"],
        "version": r["version"],
        "license": "MPL-2.0",
        "file": f"mpl-crates/{fname}",
        "upstream_url": r["source_url"],
        "sha256": got,
        "modifications": "none",
    })

gcc_ver = subprocess.check_output(["gcc", "--version"], text=True).splitlines()[0]
rustc_ver = subprocess.check_output(["rustc", "--version"], text=True).strip()
manifest = {
    "schema_version": 1,
    "pathfinder_version": ver,
    "target": "x86_64-unknown-linux-gnu",
    "toolchain": {"gcc": gcc_ver, "rustc": rustc_ver},
    "build_order": [
        "1. pf-ffmpeg (PF_OFFLINE=1 PF_DOWNLOADS_DIR=./tarballs scripts/build-ffmpeg.sh)",
        "2. libmp3lame.so.0 (PF_OFFLINE=1 PF_DOWNLOADS_DIR=./tarballs scripts/build-lame.sh)",
        "3. AppImage runtime (optional relink via appimage-runtime/type2-runtime-20251108.tar.gz)",
    ],
    "ffmpeg_and_lame_sources": ff_entries,
    "appimage_runtime_sources": ai_entries,
    "mpl2_linux_runtime_crates": mpl_entries,
}
manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
print(f"[pkg-linux] Corresponding source manifest: {len(ff_entries)} ffmpeg/lame/tool tarballs, {len(ai_entries)} appimage tarballs, {len(mpl_entries)} MPL-2.0 crates", file=sys.stderr)
PY

install -m755 scripts/build-ffmpeg.sh scripts/build-lame.sh scripts/package-linux.sh scripts/gen-licenses.py "$SRC_STAGE/scripts/"
install -m755 scripts/ffmpeg/check-gpu.sh "$SRC_STAGE/scripts/ffmpeg/check-gpu.sh"
# Windows paketindeki pf-ffmpeg.exe ve libmp3lame.dll aynı arşivlerden bu betiklerle derlenir
install -m755 scripts/build-ffmpeg-windows.sh "$SRC_STAGE/scripts/"
mkdir -p "$SRC_STAGE/scripts/windows"
# (verify-package.py depoda kalır: derlemede kullanılmaz, öz-testinde bilerek sahte bir kişisel yol taşır)
install -m644 scripts/windows/{Dockerfile,SOURCE-OFFER.txt,check.ps1,package.ps1} "$SRC_STAGE/scripts/windows/"
# OpenH264 ara katmanı (pf-ffmpeg'e derlenir; başlıklar tarballs/openh264-*.tar.gz'den alınır)
install -m644 scripts/ffmpeg/openh264-shim/pf_openh264.c "$SRC_STAGE/scripts/ffmpeg/openh264-shim/pf_openh264.c"
cp -a "$NOTICES_DIR/openh264/." "$SRC_STAGE/licenses/openh264/"
cp -a scripts/ffmpeg/keys/. "$SRC_STAGE/scripts/ffmpeg/keys/"
cp -a scripts/ffmpeg/patches/. "$SRC_STAGE/scripts/ffmpeg/patches/"
install -m755 scripts/appimage/relink.sh "$SRC_STAGE/scripts/appimage/"
install -m644 scripts/appimage/Toolchain.Dockerfile "$SRC_STAGE/scripts/appimage/"
cp -a scripts/licenses "$SRC_STAGE/scripts/"
cp -a scripts/appimage/licenses/. "$SRC_STAGE/scripts/appimage/licenses/"
install -m644 LICENSE-MIT LICENSE-APACHE THIRD_PARTY_LICENSES.md "$WORK/SOURCE-OFFER.txt" "$SRC_STAGE/"
install -m644 "$FF_OUT/buildconf.txt" "$SRC_STAGE/buildconf.txt"

cat >"$SRC_STAGE/README-REBUILD.md" <<EOF
# Pathfinder v${VER} — Offline Corresponding Source Rebuild & Relink Guide (EN / TR)

## English

FFmpeg and LAME can be built using local sources with PF_OFFLINE=1.
The upstream AppImage build needs network access for Alpine and dependencies.
The runtime archive is provided for modification and relinking.

### Prerequisites (Host Build Tools)
- Standard Linux x86_64 build toolchain: \`gcc\`, \`g++\`, \`make\`, \`nasm\`,
  \`pkg-config\`, \`python3\`, \`tar\`, \`xz\`, \`gzip\`, \`bzip2\`, \`sha256sum\`, \`strip\`,
  \`gpg\`/\`gpgv\`, and \`rustc\` (for host target triple detection).
- For AppImage runtime relinking (optional): Docker/Podman with \`alpine:3.21\`
  (or an Alpine 3.21 musl environment) with Bash and GNU coreutils on the host.

### 1. Rebuild \`pf-ffmpeg\` (FFmpeg 9.1 LGPL-2.1+ & static codecs) Offline
From the root of this extracted archive:

\`\`\`sh
PF_OFFLINE=1 PF_DOWNLOADS_DIR="\$PWD/tarballs" scripts/build-ffmpeg.sh
\`\`\`

The rebuilt binary is written to \`target/pf-ffmpeg/x86_64-unknown-linux-gnu/pf-ffmpeg\`.
To replace the bundled \`pf-ffmpeg\`, copy your rebuilt binary beside \`pathfinder\`
(e.g., \`/usr/lib/pathfinder/pf-ffmpeg\` for \`.deb\`, or inside the extracted
\`.tar.gz\` / \`AppDir/usr/bin/\` folder). To build with a modified FFmpeg or
LAME tree, unpack the desired tarball, apply your changes, and configure with
the exact flags recorded in \`buildconf.txt\`.

#### OpenH264 (headers only; Cisco binary not included)
\`build-ffmpeg.sh\` takes only the C API headers (\`codec/api/wels/*.h\`, BSD-2-Clause)
from \`tarballs/openh264-2.7.0.tar.gz\` and compiles them with Pathfinder's loader
\`scripts/ffmpeg/openh264-shim/pf_openh264.c\` (MIT OR Apache-2.0) into a small
static \`libopenh264.a\`. No OpenH264 encoder code is built. Cisco's OpenH264 binary
is not included in this archive or in the packages; users who want it download it
from Cisco through the app (Settings). Its license:
\`licenses/openh264/openh264-BINARY_LICENSE.txt\`.

### 2. Rebuild \`libmp3lame.so.0\` (LAME 4.1 LGPL-2.0+) Offline

\`\`\`sh
PF_OFFLINE=1 PF_DOWNLOADS_DIR="\$PWD/tarballs" scripts/build-lame.sh
\`\`\`

The rebuilt shared library is written to
\`target/pf-lame/x86_64-unknown-linux-gnu/libmp3lame.so.0\`. Pathfinder loads
\`libmp3lame.so.0\` dynamically via \`dlopen\` from beside the executable, so you
can replace it directly without rebuilding \`pathfinder\`.

### 3. Rebuild / Relink AppImage \`type2-runtime\` ${RT_TAG} (with Modified \`libfuse\` 3.15.0)
From the extracted source directory, prepare an Alpine build image once
(network required for Alpine packages). Only use a verified original AppImage.
The runtime offset query runs that executable. A custom libfuse patch can be
placed at appimage-runtime/local-fuse.patch (patch -p1, applied after the
original mount.c.diff). The build container runs without network access.

    docker build -t pf-runtime-tools - < scripts/appimage/Toolchain.Dockerfile
    PF_ALPINE_IMAGE=pf-runtime-tools scripts/appimage/relink.sh /absolute/path/to/trusted.AppImage

The new runtime and the original unmodified SquashFS payload are combined
under a fresh relinked.* directory. Omit the argument to build only the runtime.
The local rebuild is not guaranteed to be byte-identical to the upstream runtime.

### 4. MPL-2.0 Linux Runtime Rust Crates (21 Crates)
Unmodified \`.crate\` archives matching \`Cargo.lock\` SHA-256 digests are in
\`mpl-crates/\`. See \`manifest.json\` and \`THIRD_PARTY_LICENSES.md\`.

### 5. Windows: \`pf-ffmpeg.exe\` and \`libmp3lame.dll\`
Both are built on Linux with MinGW-w64, from the same \`tarballs/\` and patches, by
\`scripts/build-ffmpeg-windows.sh\` in the Docker image \`scripts/windows/Dockerfile\`
(network required once, for the image). \`package.ps1\` builds the Windows packages from a
checkout of the Pathfinder repository.

---

## Türkçe Özet (Çevrimdışı Yeniden Derleme ve Yeniden Bağlama)

FFmpeg ve LAME yerel kaynaklardan derlenebilir. AppImage için yukarıdaki
Docker imajını bir kez ağ erişimiyle hazırlayın. İsteğe bağlı libfuse yamasını
appimage-runtime/local-fuse.patch olarak kaydedin. Betik doğrulanmış özgün
AppImage dosyasını çalıştırarak yükün başlangıcını bulur. Yalnızca güvendiğiniz
bir dosyayı kullanın.

1. **\`pf-ffmpeg\` çevrimdışı derleme:** \`PF_OFFLINE=1 PF_DOWNLOADS_DIR="\$PWD/tarballs" scripts/build-ffmpeg.sh\` (çıktı: \`target/pf-ffmpeg/x86_64-unknown-linux-gnu/pf-ffmpeg\`; yapılandırma bayrakları \`buildconf.txt\` içinde).
2. **\`libmp3lame.so.0\` çevrimdışı derleme:** \`PF_OFFLINE=1 PF_DOWNLOADS_DIR="\$PWD/tarballs" scripts/build-lame.sh\` (Pathfinder bunu \`dlopen\` ile yan dizinden yükler; doğrudan değiştirebilirsiniz).
3. **AppImage yeniden bağlama** — Yukarıdaki ikinci komut ağsız derleme yapar ve özgün SquashFS yükünü yeni çalışma zamanına ekler. Çıktı relinked.* dizinindedir.
4. **OpenH264:** Yalnızca \`tarballs/openh264-2.7.0.tar.gz\` içindeki C API başlıkları (BSD-2-Clause) bizim ara katmanımızla (\`scripts/ffmpeg/openh264-shim/pf_openh264.c\`) derlenir. Cisco'nun OpenH264 ikilisi bu arşivde ve paketlerde yoktur (not included); isteyen kullanıcı onu uygulama içinden Cisco'dan indirir.
5. **MPL-2.0 Rust paketleri:** Linux çalışma zamanına giren 21 yamasız \`.crate\` arşivi \`mpl-crates/\` dizininde ve \`manifest.json\` içinde listelidir.
6. **Windows:** \`pf-ffmpeg.exe\` ve \`libmp3lame.dll\` aynı arşivlerden ve yamalardan, Linux'ta \`scripts/build-ffmpeg-windows.sh\` ile \`scripts/windows/Dockerfile\` imajında derlenir.
EOF

# Son güvence: hiçbir aşamada Cisco OpenH264 ikilisi ya da OpenH264 kodlayıcı kodu yok
# (iç kaynak arşivleri dahil; ad, SONAME, SHA-256 ve kod izleriyle).
python3 scripts/verify-linux-packages.py --scan-cisco "$TAR_STAGE" "$APPDIR" "$DEBROOT" "$LIC_STAGE" "$SRC_STAGE" >&2

tar --sort=name --owner=0 --group=0 --numeric-owner -C "$WORK/srcpkg" -czf "$OUT_DIR/$SRC_NAME" "pathfinder-${VER}-corresponding-source"
log "Üretildi: $OUT_DIR/$SRC_NAME ($(du -h "$OUT_DIR/$SRC_NAME" | cut -f1))"

# --- 9. Beş arşivin tamamı için SHA256SUMS.txt (kendi adını içermez) ---
(
  cd "$OUT_DIR"
  sha256sum "$TAR_NAME" "$APPIMAGE_NAME" "$DEB_NAME" "$LIC_NAME" "$SRC_NAME" > SHA256SUMS.txt
  sha256sum -c SHA256SUMS.txt
)
log "SHA256SUMS.txt doğrulandı (5 arşiv):"
cat "$OUT_DIR/SHA256SUMS.txt"
