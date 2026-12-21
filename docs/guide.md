# Pathfinder technical guide

[Home](../README.md) · [Türkçe](guide.tr.md)

## Why Pathfinder?

- **100% local & offline by design:** Pathfinder never connects to the internet on its own. There is no telemetry, no crash uploader, no background update check, and no HTTP client crate in the application workspace. The links in *Settings → About & support* only open your system browser when you explicitly click them.
- **Bundled converters:** Every decoder and encoder ships with the package (`pathfinder`, `pf-ffmpeg`, and `libmp3lame.so.0`). You do not need to install FFmpeg, ImageMagick, or LAME separately.
- **Process isolation & source safety:** Every conversion runs in an isolated worker process (`--pf-worker`) with idle timeouts and cleanup on crash or cancellation. Source files are never modified, existing outputs are never overwritten, and incomplete temporary files are cleaned up.
- **Bilingual UI:** Full English and Turkish interface (`en` / `tr`) with instant switching and persistent settings.


## Current Platform Support

| Platform | Status | Notes |
|---|---|---|
| **Linux (`x86_64`)** | **Primary target (v0.1.0 pre-release)** | Tauri 2 + WebKitGTK (`libwebkit2gtk-4.1`), built on Ubuntu 22.04 (`glibc >= 2.35`). Planned release formats: `.tar.gz`, `AppImage`, and `.deb`. |
| **Windows (`x86_64`)** | Planned (post-v0.1) | Not included in v0.1.0. Initial Windows releases will be unsigned. |
| **macOS** | Not scheduled yet | Community contributions welcome after Windows. |

## Supported Formats & Capabilities

### Format Matrix

| Category | Input Formats | Output Formats | Compression / Special Features |
|---|---|---|---|
| **Images** | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/HEIF (8/10/12-bit), JPEG XL (JXL) | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, PDF | Target file size compression ("at most N MB"), transparency preservation, ICC/nclx → sRGB, PQ/HLG HDR → SDR tone mapping |
| **Vector** | SVG | PNG, JPEG, WebP, ICO, PDF (vector) | Resolution-aware rasterization & vector PDF export |
| **PDF** | PDF | PNG, JPEG, WebP (per-page folder) | Scanned PDF size reduction (120 dpi floor; preserves selectable/OCR text, vectors, bookmarks; rejects digitally signed or encrypted PDFs to avoid breaking them) |
| **Audio** | MP3, WAV, FLAC, OGG (Vorbis/Opus), M4A/AAC, WhatsApp Opus voice notes | MP3, WAV, FLAC, OGG, M4A | Metadata tags & cover art transfer; VBR `-V 2` MP3 with Xing/Info gapless frame & ID3v2.3 via dynamically loaded LAME 4.1 |
| **Video** | MP4, MOV, MKV, WebM, AVI | MP4 (H.264), MOV, MKV, WebM (VP9+Opus), AVI, GIF, MP3, WAV, M4A, FLAC, OGG | Fast stream copy when codecs are container-compatible; optional H.264 GPU acceleration; HDR (PQ/HLG, Dolby Vision 8.x/7 base layer) → SDR BT.709 tone mapping |
| **Office** | — | — | Deferred to V2 (DOCX/XLSX/PPTX are not converted in v0.1) |

### Conditional Features & Known Limitations

- **Stream copy vs. re-encoding:** Compatible H.264/HEVC streams moving between MP4/MOV/MKV are remuxed without quality loss when possible; incompatible streams (e.g., MPEG-4 Part 2 or HDR requiring SDR tone mapping) are re-encoded.
- **GPU video acceleration (H.264):** Supported in *Settings → Performance → GPU acceleration (video)* with `Automatic` / `On` / `Off` modes. On Linux, Pathfinder probes hardware encoders in order **`NVENC → VAAPI → Vulkan → CPU`**, excludes software Vulkan devices, limits active hardware encoding to one GPU slot at a time (concurrent batch items run on CPU in parallel), and silently falls back to CPU (`libopenh264`) if drivers are absent or a hardware encode fails mid-stream. WebM (VP9), AVI, and GIF always run on CPU.
- **HDR & color:** 10-bit PQ/HLG images and video are tone-mapped to SDR BT.709 / sRGB. Dolby Vision Profile 5 (proprietary IPTPQc2 without SDR/HDR10 base layer) is not supported.
- **PDF compression:** Targets scanned page images only (`120 dpi` minimum floor with quality floor `>= 50`). Purely vector/text PDFs that cannot shrink to the requested byte limit return a clear `cannotReach` error without modifying the source. Digitally signed (`signed`) and encrypted (`encrypted`) PDFs are rejected intentionally.
- **Window minimum size:** Minimum window dimensions are `520 × 420` CSS px (`tauri.conf.json`).
- **Unsigned packages & provenance:** v0.1.0 Linux packages are **not** code-signed or PGP-signed. `SHA256SUMS.txt` verifies file integrity against corruption, not cryptographic publisher identity. Signed releases (GitHub Artifact Attestations / Cosign or release PGP signatures) are planned for a future release.

## Installation (Linux `x86_64`, `glibc >= 2.35`)

> **Release status:** Pre-release (`v0.1.0` candidate). Prebuilt packages are not published yet; until the first GitHub Release is published, build from source below. The installation steps below apply once `v0.1.0` packages are published.

### Bundled vs. System Runtime Libraries

- **Bundled in every package:** `pathfinder`, `pf-ffmpeg`, `libmp3lame.so.0`, collected notices (`licenses/app/`, `licenses/ffmpeg/`, `licenses/lame/`, plus `licenses/appimage/` in the AppImage), `THIRD_PARTY_LICENSES.md`, and `SOURCE-OFFER.txt`.
- **Required from your Linux OS (not bundled):** `glibc >= 2.35`, `libgtk-3`, `libwebkit2gtk-4.1`, and standard desktop libraries (preinstalled on most GTK desktops; resolved automatically by `.deb`). Direct `AppImage` mounting additionally requires FUSE 3 (`/dev/fuse` + `fusermount3`); without FUSE, use `--appimage-extract-and-run`.

### 1. Verify Checksums

Once published on the Releases page, download the package and `SHA256SUMS.txt` and check file integrity:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```

> Note: `SHA256SUMS.txt` verifies integrity against corruption; v0.1.0 packages are unsigned.

### 2. Debian / Ubuntu (`.deb`)

```sh
# Install (Ubuntu 22.04+, Debian 12+)
sudo apt update
sudo apt install ./pathfinder_0.1.0_amd64.deb

# Launch from your application menu or terminal
pathfinder

# Upgrade: replace 0.1.1 with the newer release version
sudo apt install ./pathfinder_0.1.1_amd64.deb

# Uninstall (preserves your settings under ~/.local/share/pathfinder)
sudo apt remove pathfinder
```

### 3. AppImage (`.AppImage`)

Requires FUSE 3 (`/dev/fuse` + `fusermount3`) for direct execution, or works without FUSE via `--appimage-extract-and-run`:

```sh
chmod +x pathfinder-0.1.0-linux-x86_64.AppImage

# Direct run (FUSE)
./pathfinder-0.1.0-linux-x86_64.AppImage

# Run in environments without FUSE (e.g., containers)
./pathfinder-0.1.0-linux-x86_64.AppImage --appimage-extract-and-run
```

To upgrade, replace the `.AppImage` file. To uninstall, delete the `.AppImage` file (your user settings remain in `~/.local/share/pathfinder`).

### 4. Portable Archive (`.tar.gz`)

```sh
tar -xzf pathfinder-0.1.0-linux-x86_64.tar.gz
./pathfinder-0.1.0-linux-x86_64/pathfinder
```

Keep `pathfinder`, `pf-ffmpeg`, and `libmp3lame.so.0` in the same directory. To upgrade or uninstall, replace or remove the extracted folder.

<a id="build"></a>

## Building from Source (Linux `x86_64`)

### Prerequisites (Build Machine Only)

- Rust `stable` (with `rustfmt` and `clippy`)
- Node.js `22+` and `npm`
- Python 3
- C/C++ toolchain (`gcc`, `g++`, `make`), `pkg-config`, `nasm`, `cmake`, `bzip2`, `xz`, `gpgv`, `curl`
- Tauri 2 / WebKitGTK development headers:
  - **Ubuntu / Debian:** `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev`
  - **Arch / CachyOS:** `webkit2gtk-4.1 gtk3 libayatana-appindicator librsvg openssl nasm cmake`
- Optional for packaging (`scripts/package-linux.sh`): `squashfs-tools`, `desktop-file-utils`, `dpkg-dev`

### Run the app

After installing the tools above, run these commands in a terminal. The first build downloads dependencies and may take a while.

```sh
git clone https://github.com/Helyosfer/pathfinder-file-converter.git
cd pathfinder-file-converter
npm ci
npm run app
./target/debug/pathfinder
```

### Build, Test & Package

```sh
npm ci

# Full verification: license freshness, rustfmt, clippy (-D warnings),
# pf-ffmpeg & libmp3lame build, Rust workspace tests, Vitest, tsc, vite build
scripts/check.sh

# Include live hardware GPU tests (on machines with NVENC/VAAPI/Vulkan)
PF_TEST_GPU=1 scripts/check.sh

# Debug desktop app (target/debug/pathfinder + pf-ffmpeg + libmp3lame.so.0)
npm run app

# Release desktop app (target/release/pathfinder + pf-ffmpeg + libmp3lame.so.0)
npm run release

# Produce .tar.gz, AppImage, .deb, licenses, corresponding-source, and SHA256SUMS.txt
scripts/package-linux.sh --max-glibc 2.35

# Verify all produced packages and run negative self-tests
python3 scripts/verify-linux-packages.py --dir dist-linux --max-glibc 2.35 --self-test-negative
```

> **Note:** Plain `cargo build --release` is intentionally blocked by `src-tauri/build.rs` so release binaries always embed a fresh frontend build via `npm run release`.

## Architecture Overview

```text
crates/pf-core/       Format detection by magic bytes, conversion matrix, ranking, output naming
crates/pf-convert/    Image (raster/HEIC/AVIF/JXL/SVG/color), PDF in/out/compress, Audio (symphonia/FLAC/Vorbis/WAV/LAME dlopen), Video (pf-ffmpeg + GPU)
crates/pf-store/      Persistent settings, profiles, and format usage ranking
src-tauri/            Tauri 2 commands, worker supervisor (--pf-worker), job concurrency limiter, system scan, support link allowlist
src/                  React 19 + TypeScript + Tailwind v4 frontend (i18n: en, tr)
scripts/              Reproducible pf-ffmpeg & LAME 4.1 builds, license generator, check.sh, Linux packager
```

- **Dependency & license hygiene:** Whenever Rust (`Cargo.lock`) or npm (`package-lock.json`) dependencies change, run `python3 scripts/gen-licenses.py --write`. Local checks fail if `THIRD_PARTY_LICENSES.md` is stale.
- **Benchmarking:** Keep large temporary videos and outputs on RAM (`tmpfs`, e.g., `/dev/shm/pf/`) to avoid SSD wear, run warmups plus repeated trials, and separate worker RSS, `pf-ffmpeg` RSS, combined concurrent RSS, and VRAM.

## Security & Privacy

- Offline by design: `default-src 'self'`, `connect-src ipc: http://ipc.localhost`, zero HTTP client crates in workspace manifests, and WebView does not hold `opener:allow-open-url`.
- `pf-ffmpeg` is compiled with `--disable-network` and only `file` / `pipe` protocols enabled.
- See [SECURITY.md](../SECURITY.md) for reporting vulnerabilities privately.

## Contributing & Roadmap

- Contributions are welcome! Read [CONTRIBUTING.md](../CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md).
- See [CHANGELOG.md](../CHANGELOG.md) for release history and [ROADMAP.md](../ROADMAP.md) for upcoming plans (Windows `x86_64`, Flatpak/AUR/winget, Office V2).

## Licensing

- **Pathfinder source code:** Dual-licensed under **MIT** ([LICENSE-MIT](../LICENSE-MIT)) or **Apache-2.0** ([LICENSE-APACHE](../LICENSE-APACHE)), at your option.
- **Main `pathfinder` binary:** Contains zero GPL/AGPL dependencies and zero statically linked LGPL code. Statically linked Rust crates (including 21 `MPL-2.0` Linux runtime crates) and bundled frontend packages (React, React DOM, IBM Plex Sans under `OFL-1.1`, i18next, Tauri packages) are indexed in `licenses/app/INDEX.md`. Entries marked SPDX metadata only still require review before binary distribution.
- **Bundled sidecar, shared library & AppImage runtime:**
  - `pf-ffmpeg` (standalone sidecar process): built from unmodified FFmpeg 9.1 (**LGPL-2.1-or-later**, without `--enable-gpl` or `--enable-nonfree`) and BSD/MIT/Zlib codec libraries. See [docs/ffmpeg.md](../docs/ffmpeg.md) and `licenses/ffmpeg/buildconf.txt` in binary packages. Note: OpenH264 source code is **BSD-2-Clause**, but Cisco's H.264 patent license applies only to Cisco-distributed binaries, not source-compiled static builds; binary distribution requires separate H.264 patent evaluation.
  - `libmp3lame.so.0` (dynamically loaded shared library via `dlopen`): built from unmodified LAME 4.1 (**LGPL-2.0-or-later**); users can replace it with any compatible build.
  - `AppImage` runtime: AppImage `type2-runtime` 20251108 (**MIT**, `Copyright (c) 2004-23 probonopd`) statically linked with `libfuse 3.15.0` (**LGPL-2.1-only**), `squashfuse 0.5.2` (`BSD-2-Clause`), `musl 1.2.5` (`MIT`), `zstd` (`BSD-3-Clause`), `zlib 1.4` (`Zlib`), and `mimalloc` (`MIT`). Full verbatim notices ship under `licenses/appimage/`.
- **Corresponding source & offline rebuilds:** Binary packages are accompanied by `pathfinder-0.1.0-corresponding-source.tar.gz` (pinned FFmpeg 9.1, LAME 4.1, codec/header tarballs with GPG signatures, AppImage `type2-runtime` + `libfuse 3.15.0` + `squashfuse 0.5.2` sources, and all 21 Linux runtime `MPL-2.0` `.crate` archives) supporting offline FFmpeg and LAME builds via `PF_OFFLINE=1`. The upstream AppImage runtime build requires network access.
- Complete 7-bucket dependency inventory: [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).
