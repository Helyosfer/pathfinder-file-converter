#!/usr/bin/env bash
# pf-ffmpeg.exe ve libmp3lame.dll'i Linux'ta, kapsayıcı içinde MinGW-w64 ile derler.
#   scripts/build-ffmpeg-windows.sh [ÇIKTI DİZİNİ]   (varsayılan: target/windows-yan)
# Docker komutu PF_DOCKER ile değiştirilebilir (ör. PF_DOCKER="sudo -n docker").
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-target/windows-yan}"
read -ra docker <<<"${PF_DOCKER:-docker}"
"${docker[@]}" build -q -t pf-win-ffmpeg:1 scripts/windows >/dev/null
mkdir -p target
"${docker[@]}" run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e PF_TARGET=x86_64-pc-windows-msvc \
  -e CARGO_TARGET_DIR=/src/target ${PF_DOWNLOADS_DIR:+-e PF_DOWNLOADS_DIR=/dl -v "$PF_DOWNLOADS_DIR:/dl:ro"} \
  -v "$PWD:/src" -w /src pf-win-ffmpeg:1 bash -euc '
    scripts/build-ffmpeg.sh; scripts/build-lame.sh
    # İkiliye statik giren MinGW-w64 (crt, winpthreads) ve GCC (libgcc) çalışma zamanı bildirimleri.
    for p in mingw-w64-common gcc-mingw-w64-base; do
      cp "/usr/share/doc/$p/copyright" "target/pf-ffmpeg/$PF_TARGET/licenses/$p-$(dpkg-query -W -f "\${Version}" "$p" | tr -c "A-Za-z0-9.\n" _)-copyright"
    done'
T=x86_64-pc-windows-msvc
rm -rf -- "$out.tmp"; mkdir -p "$out.tmp/licenses"
cp "target/pf-ffmpeg/$T/pf-ffmpeg.exe" "target/pf-lame/$T/libmp3lame.dll" "target/pf-ffmpeg/$T/buildconf.txt" "$out.tmp/"
cp target/pf-ffmpeg/$T/licenses/* "$out.tmp/licenses/"
cp target/pf-lame/$T/licenses/* "$out.tmp/licenses/"
(cd "$out.tmp" && sha256sum pf-ffmpeg.exe libmp3lame.dll >SHA256SUMS.txt)
rm -rf -- "$out"; mv "$out.tmp" "$out"
ls -l "$out"
