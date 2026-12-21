#!/usr/bin/env bash
set -euo pipefail
# Only use a verified original AppImage. The offset query executes its runtime.
if (( $# > 1 )); then echo "Usage: $0 [trusted.AppImage]" >&2; exit 2; fi
if (( $# )); then original="$(realpath "$1")"; fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root/appimage-runtime"
sha256sum -c <<'SUMS'
4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95  type2-runtime-20251108.tar.gz
SUMS
out="$(mktemp -d "$root/relinked.XXXXXXXX")"
echo "Output $out"
docker run --pull=never --rm --network none -v "$PWD:/archives:ro" -v "$out:/out" \
    -e "OWNER=$(id -u):$(id -g)" -i "${PF_ALPINE_IMAGE:?Set PF_ALPINE_IMAGE to the prepared Alpine toolchain image}" bash -es <<'BUILD'
mkdir /build
cd /build
tar xf /archives/type2-runtime-20251108.tar.gz --strip-components=1
sed -i -e '/^wget .*libfuse/c cp /archives/fuse-3.15.0.tar.xz .' \
       -e '/^wget .*squashfuse/c cp /archives/squashfuse-0.5.2.tar.gz 0.5.2.tar.gz' \
       -e '/^patch .*mount.c.diff/a if test -f /archives/local-fuse.patch; then patch -p1 < /archives/local-fuse.patch; fi' \
       scripts/common/install-dependencies.sh
bash scripts/common/install-dependencies.sh
bash scripts/build-runtime.sh
cp out/runtime-x86_64 /out/
chown "$OWNER" /out/runtime-x86_64
BUILD
if [ "$#" = 1 ]; then
  offset="$("$original" --appimage-offset)"
  [[ "$offset" =~ ^[1-9][0-9]*$ ]]
  cat "$out/runtime-x86_64" > "$out/pathfinder.AppImage"
  tail -c "+$((offset+1))" "$original" >> "$out/pathfinder.AppImage"
  chmod +x "$out/pathfinder.AppImage"
fi
