#!/usr/bin/env bash
# Pathfinder'ın ffmpeg yan ikilisini (pf-ffmpeg) kaynaktan, tekrarlanabilir biçimde derler.
#
#   scripts/build-ffmpeg.sh                    derler (önbellekteyse hiçbir şey yapmaz),
#                                              ikilinin yolunu stdout'a yazar
#   scripts/build-ffmpeg.sh --install debug    ayrıca target/debug/pf-ffmpeg olarak kopyalar
#   scripts/build-ffmpeg.sh --install release  ayrıca target/release/pf-ffmpeg olarak kopyalar
#
# Çıktı: target/pf-ffmpeg/<hedef-üçlü>/pf-ffmpeg (+ licenses/, buildconf.txt).
# Önbellek: target/pf-ffmpeg/cache (indirmeler, kaynaklar, ara kütüphaneler, günlükler).
#
# Her kaynak resmî yerinden indirilir; SHA-256 bu dosyada sabittir ve derlemeden önce
# denetlenir. İmzası olanlar (ffmpeg, dav1d, zlib, meson, libva, libdrm) ayrıca scripts/ffmpeg/keys/
# içindeki genel anahtarlarla gpgv ile doğrulanır. Ayrıntılar ve gerekçeler: docs/ffmpeg.md.
#
# Lisans: LGPL uyumlu parçalar (--enable-gpl/--enable-nonfree/--enable-version3 yok).
# Ağ: --disable-network, protokollerden yalnızca file ve pipe.
#
# Sudo istemez, sisteme hiçbir şey kurmaz, ~/.local/share/pathfinder'a dokunmaz. Derleme
# aracı olarak meson ve ninja bu makinede yoksa onlar da sabit sürümden, doğrulanarak
# önbelleğe indirilir (dav1d, libdrm ve libva için gerekir; ürüne girmez).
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
    *) echo "kullanım: scripts/build-ffmpeg.sh [--install debug|release]" >&2; exit 2 ;;
  esac
done

log() { printf '[pf-ffmpeg] %s\n' "$*" >&2; }
die() { printf '[pf-ffmpeg] HATA: %s\n' "$*" >&2; exit 1; }

# ---------------------------------------------------------------------------
# Sabit sürümler ve sağlamalar. Bir sürümü değiştirirken: yeni SHA-256'yı yayımlayanın
# sayfasından (ya da imzalı arşivden) al, docs/ffmpeg.md'deki tabloyu güncelle.
# Biçim: ad|sürüm|dosya adı|URL|sha256|imza anahtarı (scripts/ffmpeg/keys/<ad>.asc, yoksa -)
# ---------------------------------------------------------------------------
SOURCES=(
  "ffmpeg|9.1|ffmpeg-9.1.tar.xz|https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz|1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433|ffmpeg"
  "openh264|2.7.0|openh264-2.7.0.tar.gz|https://github.com/cisco/openh264/archive/refs/tags/v2.7.0.tar.gz|5178775c8b440073e70920e97d195efff721c0e56d0a78cc82c919e95d54924d|-"
  "libvpx|1.17.0|libvpx-1.17.0.tar.gz|https://github.com/webmproject/libvpx/archive/refs/tags/v1.17.0.tar.gz|1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a|-"
  "opus|1.6.1|opus-1.6.1.tar.gz|https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz|6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1|-"
  "dav1d|1.5.5|dav1d-1.5.5.tar.xz|https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz|ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e|videolan"
  "lame|4.1|lame-4.1.tar.gz|https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz|9e429838b6f7d222c1c8b13aba22adf51a3dbb5e85ef835a1a9dc3d17967bb11|-"
  "zlib|1.4|zlib-1.4.tar.xz|https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.xz|4f11c512053d7bab8d9e9b89bde3575add3e4c50a383b42ef6cb837035fc5a7c|zlib"
  "libdrm|2.4.134|libdrm-2.4.134.tar.xz|https://dri.freedesktop.org/libdrm/libdrm-2.4.134.tar.xz|ac5e74d157830eb8bee44c6a6bf3ad49774ef0dd2a72bdad74a8f20308b52a95|libdrm"
  "libva|2.24.1|libva-2.24.1.tar.bz2|https://github.com/intel/libva/releases/download/2.24.1/libva-2.24.1.tar.bz2|eec6050b52876f229bd35e9df17cd31a06785e18e6f7990c445b584628483d67|libva"
  "vkheaders|1.4.357.0|Vulkan-Headers-1.4.357.0.tar.gz|https://github.com/KhronosGroup/Vulkan-Headers/archive/refs/tags/vulkan-sdk-1.4.357.0.tar.gz|e87dce08116151f6b6d7de6b6faf41498e87e6cf848ff16fa3bd5402190ad4a3|-"
  "nvheaders|12.1.14.0|nv-codec-headers-n12.1.14.0.tar.gz|https://github.com/FFmpeg/nv-codec-headers/archive/refs/tags/n12.1.14.0.tar.gz|2fefaa227d2a3b4170797796425a59d1dd2ed5fd231db9b4244468ba327acd0b|-"
  # Yalnızca derleme aracı (dav1d, libdrm, libva için); ürüne girmez.
  "meson|1.12.1|meson-1.12.1.tar.gz|https://github.com/mesonbuild/meson/releases/download/1.12.1/meson-1.12.1.tar.gz|ab0a6ca09f8ef70c564c8241fb5a23957886a0b53fb58412b5e07eaf07dba743|meson"
  "ninja|1.13.2|ninja-1.13.2.tar.gz|https://github.com/ninja-build/ninja/archive/refs/tags/v1.13.2.tar.gz|974d6b2f4eeefa25625d34da3cb36bdcebe7fbce40f4c16ac0835fd1c0cbae17|-"
)
# İmza anahtarlarının parmak izleri (scripts/ffmpeg/keys/*.asc bunlarla karşılaştırılır).
declare -A KEY_FPR=(
  [ffmpeg]=FCF986EA15E6E293A5644F10B4322F04D67658D8
  [videolan]=65F7C6B4206BD057A7EB73787180713BE58D1ADC
  [zlib]=5ED46A6721D365587791E2AA783FCD8E58BCAFBA
  [libdrm]=34FF9526CFEF0E97A340E2E40FDE7BE0E88F5E48
  [libva]=421E5C3C1148E3DB9372378E8B99990502A81421
  [meson]=19E2D6D9B46D8DAA6288F877C24E631BABB1FE70
)

declare -A VER FILE URL SHA KEY
for s in "${SOURCES[@]}"; do
  IFS='|' read -r n v f u h k <<<"$s"
  VER[$n]=$v; FILE[$n]=$f; URL[$n]=$u; SHA[$n]=$h; KEY[$n]=$k
done

# ---------------------------------------------------------------------------
# Hedef. Şimdilik yalnızca x86_64 Linux (glibc). Windows için yapılacaklar docs/ffmpeg.md.
# ---------------------------------------------------------------------------
command -v rustc >/dev/null || die "rustc bulunamadı (hedef üçlüsü için gerekir)"
TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
case "$TRIPLE" in
  x86_64-unknown-linux-gnu) EXE="" ;;
  *) die "bu hedef henüz desteklenmiyor: $TRIPLE (bkz. docs/ffmpeg.md, Windows notları)" ;;
esac

OUT="$TARGET_DIR/pf-ffmpeg/$TRIPLE"
BIN="$OUT/pf-ffmpeg$EXE"
CACHE="$TARGET_DIR/pf-ffmpeg/cache"
DL="$CACHE/downloads"
WORK="$CACHE/$TRIPLE"
SRC="$WORK/src"
PREFIX="$WORK/prefix"
TOOLS="$WORK/tools"
STAMPS="$WORK/stamps"
LOGS="$WORK/logs"

JOBS="$(nproc 2>/dev/null || echo 4)"

# Ortamdan sızabilecek ayarlar temizlenir: derleme yalnızca bu betiğe bağlı olsun.
unset CFLAGS CXXFLAGS CPPFLAGS LDFLAGS LIBS PKG_CONFIG_PATH PKG_CONFIG_SYSROOT_DIR MAKEFLAGS MFLAGS
export LC_ALL=C SOURCE_DATE_EPOCH=0
export PKG_CONFIG_LIBDIR="$PREFIX/lib/pkgconfig"
# Kaynaklar depo içinde (target/) açılıyor: sürüm betikleri (OpenH264, libvpx, dav1d) üstteki
# Pathfinder deposunu bulup onun işleme kimliğini ikiliye gömmesin.
export GIT_CEILING_DIRECTORIES="$SRC"

# Bütün bileşenleri etkileyen ortak ayarlar (yukarıdakiler) değişince artırılır: hepsi
# yeniden derlenir.
COMMON_RECIPE=2

# Güvenilmeyen dosya çözen kod için ucuz sertleştirme.
HARDEN="-fstack-protector-strong -fstack-clash-protection"

# Kopyalama (--install) ve "güncel mi" denetimi -------------------------------
install_copy() {
  [ -n "$install_profile" ] || return 0
  local dest_dir="$TARGET_DIR/$install_profile" dest
  dest="$dest_dir/pf-ffmpeg$EXE"
  mkdir -p "$dest_dir"
  if [ -f "$dest" ] && cmp -s "$BIN" "$dest"; then return 0; fi
  cp "$BIN" "$dest.tmp.$$"
  chmod 755 "$dest.tmp.$$"
  mv -f "$dest.tmp.$$" "$dest"
  log "kopyalandı: $dest"
}

# Tarif: sürümler + sağlamalar + bu betiğin kendisi + derleyici. Biri değişirse yeniden derlenir.
compiler_id="$( (gcc --version | head -1; g++ --version | head -1; nasm -v) 2>/dev/null || true)"
# Bileşen tarifi: sürüm + sağlama + derleme işlevinin metni + ek ayarlar + derleyici (özeti).
recipe_of() { # $1: bileşen adı, $2...: ek girdiler
  local n="$1"; shift
  { printf '%s %s %s\n' "$n" "${VER[$n]}" "${SHA[$n]}"; declare -f "build_$n"
    printf '%s\n' "$COMMON_RECIPE" "$HARDEN" "$compiler_id" "$@"; } | sha256sum | cut -d' ' -f1
}
SCRIPT_SUM="$(sha256sum "$ROOT/scripts/build-ffmpeg.sh" "$ROOT/scripts/ffmpeg/check-gpu.sh" | cut -d' ' -f1)"
FULL_RECIPE="$(printf '%s\n' "${SOURCES[@]}" "$SCRIPT_SUM" "$compiler_id" | sha256sum | cut -d' ' -f1)"

# Aynı anda iki çalıştırma (ör. check.sh ile npm run app) önbelleği bozmasın.
mkdir -p "$CACHE"
if command -v flock >/dev/null; then
  exec 9>"$CACHE/.lock"
  flock 9
fi

if [ -x "$BIN" ] && [ "$(cat "$OUT/recipe" 2>/dev/null)" = "$FULL_RECIPE" ]; then
  install_copy
  printf '%s\n' "$BIN"
  exit 0
fi

# Araçlar ------------------------------------------------------------------------
for t in gcc g++ make nasm pkg-config python3 curl tar xz gzip bzip2 sha256sum cmp strip ldd; do
  command -v "$t" >/dev/null || die "$t bulunamadı (derleme makinesinde gerekir)"
done

mkdir -p "$DL" "$SRC" "$PREFIX" "$TOOLS" "$STAMPS" "$LOGS" "$OUT"

# İndirme + doğrulama ------------------------------------------------------------
verify_sig() { # $1 ad, $2 dosya, $3 imza
  local k="${KEY[$1]}" home fpr
  [ "$k" != "-" ] || return 0
  if ! command -v gpgv >/dev/null || ! command -v gpg >/dev/null; then
    log "uyarı: gpg/gpgv yok, $1 imzası denetlenmedi (SHA-256 denetlendi)"
    return 0
  fi
  home="$(mktemp -d "$CACHE/gnupg.XXXXXX")"
  chmod 700 "$home"
  GNUPGHOME="$home" gpg -q --batch --import "$ROOT/scripts/ffmpeg/keys/$k.asc" 2>/dev/null
  fpr="$(GNUPGHOME="$home" gpg --batch --with-colons --fingerprint 2>/dev/null | awk -F: '$1=="fpr"{print $10; exit}')"
  if [ "$fpr" != "${KEY_FPR[$k]}" ]; then
    rm -rf -- "$home"
    die "$k anahtarının parmak izi beklenen değil: $fpr"
  fi
  GNUPGHOME="$home" gpg -q --batch --export > "$home/kr.gpg"
  if ! gpgv --keyring "$home/kr.gpg" "$3" "$2" 2>"$home/out"; then
    cat "$home/out" >&2
    rm -rf -- "$home"
    die "$1 imzası doğrulanamadı"
  fi
  rm -rf -- "$home"
  log "$1: imza doğru (${KEY_FPR[$k]})"
}

fetch() { # $1 ad → $DL/<dosya>, doğrulanmış
  local n="$1" f="${FILE[$1]}" got ext=asc
  if [ "$n" = libdrm ]; then ext=sig; fi
  if [ -f "$DL/$f" ] && [ -f "$DL/$f.ok" ]; then return 0; fi
  if [ -n "${PF_DOWNLOADS_DIR:-}" ] && [ -f "$PF_DOWNLOADS_DIR/$f" ]; then
    cp -f "$PF_DOWNLOADS_DIR/$f" "$DL/$f.part"
    if [ "${KEY[$n]}" != "-" ]; then
      if [ -f "$PF_DOWNLOADS_DIR/$f.$ext" ]; then
        cp -f "$PF_DOWNLOADS_DIR/$f.$ext" "$DL/$f.$ext"
      elif [ "${PF_OFFLINE:-0}" = "1" ]; then
        rm -f -- "$DL/$f.part"
        die "çevrimdışı kipte eksik imza dosyası: $PF_DOWNLOADS_DIR/$f.$ext"
      fi
    fi
  elif [ "${PF_OFFLINE:-0}" = "1" ]; then
    die "çevrimdışı kipte eksik kaynak arşivi: $f (PF_DOWNLOADS_DIR=${PF_DOWNLOADS_DIR:-tanımsız})"
  else
    log "$n ${VER[$n]} indiriliyor: ${URL[$n]}"
    curl -fsSL --retry 3 --proto '=https' --tlsv1.2 -o "$DL/$f.part" "${URL[$n]}" || die "$n indirilemedi"
  fi
  got="$(sha256sum "$DL/$f.part" | cut -d' ' -f1)"
  if [ "$got" != "${SHA[$n]}" ]; then
    rm -f -- "$DL/$f.part"
    die "$n SHA-256 tutmuyor: beklenen ${SHA[$n]}, gelen $got"
  fi
  if [ "${KEY[$n]}" != "-" ]; then
    if [ ! -f "$DL/$f.$ext" ]; then
      [ "${PF_OFFLINE:-0}" != "1" ] || die "çevrimdışı kipte imza indirilemez: $f.$ext"
      curl -fsSL --retry 3 --proto '=https' --tlsv1.2 -o "$DL/$f.$ext" "${URL[$n]}.$ext" || die "$n imzası indirilemedi"
    fi
    verify_sig "$n" "$DL/$f.part" "$DL/$f.$ext"
  fi
  mv -f "$DL/$f.part" "$DL/$f"
  printf '%s  %s\n' "$got" "$f" > "$DL/$f.ok"
  log "$n: SHA-256 doğru"
}

# Her derlemede kaynak yeniden açılır ve SHA-256 yeniden denetlenir (önbellek bozulmuşsa yakalanır).
unpack() { # $1 ad → $SRC/<ad>
  local n="$1" f="${FILE[$1]}"
  fetch "$n"
  [ "$(sha256sum "$DL/$f" | cut -d' ' -f1)" = "${SHA[$n]}" ] || die "önbellekteki $f bozuk; silip yeniden çalıştırın"
  rm -rf -- "${SRC:?}/$n"
  mkdir -p "$SRC/$n"
  tar -xf "$DL/$f" -C "$SRC/$n" --strip-components=1 --no-same-owner
}

run_logged() { # $1 ad, geri kalanı komut
  local n="$1"; shift
  if ! "$@" >>"$LOGS/$n.log" 2>&1; then
    tail -n 40 "$LOGS/$n.log" >&2
    die "$n derlenemedi (tam günlük: $LOGS/$n.log)"
  fi
}

# Bileşen güncel mi? Değilse derle ve damgala.
component() { # $1 ad, $2 tarif, $3 derleme işlevi
  local n="$1" recipe="$2" fn="$3"
  if [ "$(cat "$STAMPS/$n" 2>/dev/null)" = "$recipe" ]; then return 0; fi
  rm -f -- "$STAMPS/$n"
  : >"$LOGS/$n.log"
  local t0=$SECONDS
  log "$n ${VER[$n]} derleniyor"
  unpack "$n"
  "$fn"
  printf '%s' "$recipe" >"$STAMPS/$n"
  log "$n bitti ($((SECONDS - t0)) sn)"
}

# Derleme araçları: meson + ninja (yalnızca dav1d için) ---------------------------
build_ninja() {
  cd "$SRC/ninja"
  run_logged ninja python3 configure.py --bootstrap
  mkdir -p "$TOOLS/bin"
  install -m 755 ninja "$TOOLS/bin/ninja"
}
build_meson() {
  rm -rf -- "${TOOLS:?}/meson"
  cp -a "$SRC/meson" "$TOOLS/meson"
}

# Yapılandırma satırı ikiliye gömülür (ffmpeg -buildconf, libvpx sürüm bilgisi): derleme
# makinesinin dizin yolu (kullanıcı adı dahil) ürüne girmesin.
hide_paths() { # $1: üretilmiş dosya
  grep -q -- "$WORK" "$1" || die "$1 içinde beklenen yol yok"
  sed -i "s|$WORK|<pf-cache>|g" "$1"
}

# Kütüphaneler (statik, $PREFIX altına) -------------------------------------------
build_zlib() {
  cd "$SRC/zlib"
  run_logged zlib env CFLAGS="-O2 $HARDEN" ./configure --prefix="$PREFIX" --static
  run_logged zlib make -j"$JOBS"
  run_logged zlib make install
}

build_openh264() {
  cd "$SRC/openh264"
  # libstdc++ statik bağlansın diye pkg-config dosyasına -l:libstdc++.a yazılır.
  local mk=(OS=linux ARCH=x86_64 USE_ASM=Yes BUILDTYPE=Release PREFIX="$PREFIX"
    "STATIC_LDFLAGS=-l:libstdc++.a -lpthread -lm")
  run_logged openh264 env CFLAGS="$HARDEN" CXXFLAGS="$HARDEN" make -j"$JOBS" "${mk[@]}" libraries
  run_logged openh264 env CFLAGS="$HARDEN" CXXFLAGS="$HARDEN" make "${mk[@]}" install-static
}

build_libvpx() {
  mkdir -p "$SRC/libvpx/_build"
  cd "$SRC/libvpx/_build"
  run_logged libvpx ../configure --prefix="$PREFIX" --target=x86_64-linux-gcc --as=nasm \
    --enable-static --disable-shared --enable-pic --disable-examples --disable-tools \
    --disable-docs --disable-unit-tests --disable-install-bins --disable-install-srcs \
    --enable-vp8 --enable-vp9 --extra-cflags="$HARDEN"
  hide_paths vpx_config.c
  run_logged libvpx make -j"$JOBS"
  run_logged libvpx make install
}

build_opus() {
  cd "$SRC/opus"
  run_logged opus env CFLAGS="-O2 $HARDEN" ./configure --prefix="$PREFIX" \
    --disable-shared --enable-static --disable-doc --disable-extra-programs
  run_logged opus make -j"$JOBS"
  run_logged opus make install
}

build_lame() {
  cd "$SRC/lame"
  run_logged lame env CFLAGS="-O2 $HARDEN" ./configure --prefix="$PREFIX" \
    --disable-shared --enable-static --disable-frontend --disable-decoder
  run_logged lame make -j"$JOBS"
  run_logged lame make install
}

build_dav1d() {
  cd "$SRC/dav1d"
  run_logged dav1d env NINJA="$TOOLS/bin/ninja" PATH="$TOOLS/bin:$PATH" \
    python3 "$TOOLS/meson/meson.py" setup _build --prefix="$PREFIX" --libdir=lib \
    --buildtype=release --default-library=static -Denable_tools=false \
    -Denable_tests=false -Denable_examples=false -Dc_args="$HARDEN"
  run_logged dav1d env PATH="$TOOLS/bin:$PATH" "$TOOLS/bin/ninja" -C _build -j"$JOBS"
  run_logged dav1d env PATH="$TOOLS/bin:$PATH" "$TOOLS/bin/ninja" -C _build install
}

MESON=(env NINJA="$TOOLS/bin/ninja" PATH="$TOOLS/bin:$PATH" python3 "$TOOLS/meson/meson.py")
NINJA=(env PATH="$TOOLS/bin:$PATH" "$TOOLS/bin/ninja")

build_libdrm() {
  # libdrm: yalnızca çekirdek (drmGetVersion, aygıt listesi); sürücüye özel kütüphaneler kapalı.
  cd "$SRC/libdrm"
  run_logged libdrm "${MESON[@]}" setup _build --prefix="$PREFIX" --libdir=lib --buildtype=release \
    --default-library=static -Dc_args="$HARDEN" \
    -Dintel=disabled -Dradeon=disabled -Damdgpu=disabled -Dnouveau=disabled -Dvmwgfx=disabled \
    -Domap=disabled -Dexynos=disabled -Dfreedreno=disabled -Dtegra=disabled -Detnaviv=disabled \
    -Dcairo-tests=disabled -Dman-pages=disabled -Dvalgrind=disabled -Dinstall-test-programs=false \
    -Dudev=false -Dtests=false
  run_logged libdrm "${NINJA[@]}" -C _build -j"$JOBS" install
}

build_libva() {
  # libva: statik (shared_library → library + default_library=static). Sürücü arama yolu: Debian/Ubuntu, Fedora/openSUSE, Arch/CachyOS, NixOS,
  # /usr/local. (LIBVA_DRIVERS_PATH ortam değişkeni yine geçerlidir.)
  local DRIVERDIRS="/usr/lib/x86_64-linux-gnu/dri:/usr/lib64/dri:/usr/lib/dri:/run/opengl-driver/lib/dri:/usr/local/lib/x86_64-linux-gnu/dri:/usr/local/lib/dri"
  cd "$SRC/libva"
  sed -i 's/\bshared_library(/library(/' va/meson.build
  grep -q 'shared_library(' va/meson.build && die "libva: shared_library kaldı"
  run_logged libva "${MESON[@]}" setup _build --prefix="$PREFIX" --libdir=lib --sysconfdir=/etc --buildtype=release \
    --default-library=static -Dc_args="$HARDEN" -Ddriverdir="$DRIVERDIRS" -Dwith_x11=no -Dwith_glx=no -Dwith_wayland=no \
    -Ddisable_drm=false -Denable_docs=false
  run_logged libva "${NINJA[@]}" -C _build -j"$JOBS" install
  ls "$PREFIX"/lib/libva.a "$PREFIX"/lib/libva-drm.a >/dev/null || die "libva statik arşivleri yok"
  if compgen -G "$PREFIX/lib/libva*.so*" >/dev/null; then die "libva paylaşımlı kütüphane üretti"; fi
}

build_vkheaders() {
  # Vulkan başlıkları (yalnızca derleme zamanı).
  rm -rf -- "$PREFIX/include/vulkan" "$PREFIX/include/vk_video"
  cp -a "$SRC/vkheaders/include/vulkan" "$SRC/vkheaders/include/vk_video" "$PREFIX/include/"
}

build_nvheaders() {
  cd "$SRC/nvheaders"
  run_logged nvheaders make PREFIX="$PREFIX" install
}

# ffmpeg yapılandırması. Değiştirirken docs/ffmpeg.md'yi de güncelle.
FFMPEG_CONFIG=(
  --disable-gpl --disable-nonfree --disable-version3
  --disable-autodetect --enable-pthreads --enable-zlib
  --disable-network --disable-protocols --enable-protocol=file,pipe
  --disable-devices --disable-ffplay --disable-ffprobe --disable-doc --disable-debug
  # lavfi donanım değil, süzgeçten kaynak üretir (testsrc2, sine…): testler örnek videoyu
  # sistem ffmpeg'i olmadan üretebilsin. Kendiliğinden seçilmez, yalnızca "-f lavfi" ile.
  --enable-indev=lavfi
  # Girdinin başka dosyaları açmasına yol açan çözümleyiciler kapalı (oynatma listesi,
  # birleştirme listesi, resim dizisi kalıbı, kardeş dosya okuyanlar).
  --disable-demuxer=hls,concat,image2,mlv,vobsub
  --enable-static --disable-shared
  --enable-libopenh264 --enable-libvpx --enable-libopus --enable-libdav1d --enable-libmp3lame
  --enable-vaapi --enable-libdrm --enable-vulkan --enable-ffnvcodec --enable-nvenc
  --extra-version=pathfinder
)

build_ffmpeg() {
  mkdir -p "$SRC/ffmpeg/_build"
  cd "$SRC/ffmpeg/_build"
  run_logged ffmpeg ../configure "${FFMPEG_CONFIG[@]}" \
    --pkg-config=pkg-config --pkg-config-flags=--static \
    --extra-cflags="-I$PREFIX/include $HARDEN" \
    --extra-ldflags="-L$PREFIX/lib -static-libgcc"
  hide_paths config.h
  run_logged ffmpeg make -j"$JOBS" ffmpeg
}

# Çalıştır ------------------------------------------------------------------------
T0=$SECONDS
for n in ninja meson zlib openh264 libvpx opus lame; do
  component "$n" "$(recipe_of "$n")" "build_$n"
done
component dav1d "$(recipe_of dav1d "$(cat "$STAMPS"/{meson,ninja})")" build_dav1d
component libdrm "$(recipe_of libdrm "$(cat "$STAMPS"/{meson,ninja})")" build_libdrm
component libva "$(recipe_of libva "$(cat "$STAMPS/libdrm")")" build_libva
for n in vkheaders nvheaders; do
  component "$n" "$(recipe_of "$n")" "build_$n"
done
# ffmpeg'in tarifi kütüphanelerinkileri de kapsar: biri değişince ffmpeg de yeniden bağlanır.
ff_recipe="$(recipe_of ffmpeg "${FFMPEG_CONFIG[@]}" "$(cat "$STAMPS"/{zlib,openh264,libvpx,opus,lame,dav1d,libdrm,libva,vkheaders,nvheaders})")"
component ffmpeg "$ff_recipe" build_ffmpeg

# Çıktı: önce geçici adla, denetimden sonra yerine taşınır (yarım ikili kalmaz).
FF="$SRC/ffmpeg/_build/ffmpeg$EXE"
[ -x "$FF" ] || die "ffmpeg ikilisi bulunamadı"
cp "$FF" "$BIN.tmp.$$"
strip --strip-all "$BIN.tmp.$$"

# Son denetimler: yasak protokol, GPL/nonfree/version3, beklenmeyen paylaşımlı kütüphane yok.
if grep -aFq -- "$WORK/" "$BIN.tmp.$$"; then
  rm -f -- "$BIN.tmp.$$"
  die "derleme dizini ikiliye gömüldü"
fi
protocols="$("$BIN.tmp.$$" -hide_banner -protocols 2>/dev/null | sed -n '/^Input:/,$p' | grep -vE '^(Input|Output):$' | sort -u | tr -d ' ' | tr '\n' ' ')"
if [ "$protocols" != "file pipe " ]; then
  rm -f -- "$BIN.tmp.$$"
  die "beklenmeyen protokoller: $protocols"
fi
conf="$("$BIN.tmp.$$" -hide_banner -buildconf 2>/dev/null)"
if grep -qE -- '--enable-(gpl|nonfree|version3)' <<<"$conf"; then
  rm -f -- "$BIN.tmp.$$"
  die "lisans dışı yapılandırma"
fi
"$BIN.tmp.$$" -hide_banner -L 2>/dev/null | grep -q 'GNU Lesser General Public' || {
  rm -f -- "$BIN.tmp.$$"
  die "ikili LGPL değil"
}
if command -v ldd >/dev/null; then
  bad="$(ldd "$BIN.tmp.$$" | awk '{print $1}' | grep -vE '^(linux-vdso\.so|/lib64/ld-linux-x86-64\.so|libc\.so|libm\.so|libmvec\.so|libpthread\.so|libdl\.so|librt\.so)' || true)"
  if [ -n "$bad" ]; then
    rm -f -- "$BIN.tmp.$$"
    die "beklenmeyen paylaşımlı kütüphaneler: $bad"
  fi
fi

bash "$ROOT/scripts/ffmpeg/check-gpu.sh" "$BIN.tmp.$$" || {
  rm -f -- "$BIN.tmp.$$"
  die "GPU denetimi başarısız"
}

# Lisans metinleri (dağıtımda ikiliyle birlikte verilir).
rm -rf -- "${OUT:?}/licenses.tmp"
mkdir -p "$OUT/licenses.tmp"
lic() { cp "$SRC/$1/$2" "$OUT/licenses.tmp/$1-${VER[$1]}-$(basename "$2")"; }
lic ffmpeg COPYING.LGPLv2.1
lic ffmpeg LICENSE.md
lic openh264 LICENSE
lic libvpx LICENSE
lic libvpx PATENTS
lic opus COPYING
lic dav1d COPYING
lic lame COPYING
lic zlib LICENSE
lic libva COPYING
lic vkheaders LICENSE.md
for f in "$SRC"/vkheaders/LICENSES/*; do lic vkheaders "LICENSES/$(basename "$f")"; done
for f in "$SRC"/nvheaders/include/ffnvcodec/*.h "$SRC"/libdrm/xf86*.{c,h}; do
  awk '/Permission is hereby granted/ { found=1 } { print } found && /\*\// { exit } END { if (!found) exit 1 }' "$f" >"$OUT/licenses.tmp/$(basename "$f").txt"
done
rm -rf -- "${OUT:?}/licenses"
mv "$OUT/licenses.tmp" "$OUT/licenses"
printf '%s\n' "$conf" >"$OUT/buildconf.txt"

mv -f "$BIN.tmp.$$" "$BIN"
printf '%s' "$FULL_RECIPE" >"$OUT/recipe"
log "hazır: $BIN ($(du -h "$BIN" | cut -f1), $((SECONDS - T0)) sn)"
install_copy
printf '%s\n' "$BIN"
