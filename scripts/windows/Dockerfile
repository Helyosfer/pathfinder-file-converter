# pf-ffmpeg.exe ve libmp3lame.dll için çapraz derleme ortamı (scripts/build-ffmpeg-windows.sh).
# Taban imaj özetle sabit (etiket değil): ubuntu:24.04. Derleyicinin çalışma zamanı ikiliye girer;
# bildirimleri build-ffmpeg-windows.sh bu imajdan alır.
FROM ubuntu@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09
RUN apt-get update && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64-posix g++-mingw-w64-x86-64-posix binutils-mingw-w64-x86-64 gcc g++ make nasm pkg-config python3 curl ca-certificates tar xz-utils gzip bzip2 gnupg gpgv clang llvm file diffutils patch perl util-linux && rm -rf /var/lib/apt/lists/*
