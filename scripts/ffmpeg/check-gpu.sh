#!/usr/bin/env bash
# Bu kontrol kart ya da sürücü gerektirmez. Gerçek kodlama sınaması motorda.
set -euo pipefail
bin="${1:?pf-ffmpeg yolu gerekli}"
encoders="$("$bin" -hide_banner -encoders)"
for api in nvenc vaapi vulkan; do
  grep -Eq "[[:space:]]h264_${api}[[:space:]]" <<<"$encoders" || {
    echo "H.264 kodlayıcısı eksik: $api" >&2
    exit 1
  }
done
deps="$(ldd "$bin")"
if grep -Eq 'lib(va|drm|vulkan|cuda|nvidia)' <<<"$deps"; then
  echo "GPU sürücüsüne veya sistem kütüphanesine doğrudan bağlanıldı" >&2
  exit 1
fi
