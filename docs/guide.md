# Pathfinder technical guide

[Home](../README.en.md) · [Visual tour](tour.md) · [Türkçe](guide.tr.md)

## Why Pathfinder?

- **Local by design:** Your files stay on your computer. Conversions run locally. There is no telemetry, no crash uploader, and no background update check. Optional video components are downloaded from the official provider only when you ask. The links in *Settings → About & support* only open your browser when you click them.
- **Bundled converters:** The converters ship with the package (`pathfinder`, `pf-ffmpeg`, and `libmp3lame.so.0`). You do not need to install FFmpeg, ImageMagick, LAME, or an office program. On Linux, some MP4, MOV and MKV conversions need Cisco's free OpenH264 component; you can download it in *Settings*. Windows does not need it.
- **Process isolation & source safety:** Every conversion runs in an isolated worker process (`--pf-worker`) with idle timeouts, a memory limit (three quarters of the computer's memory, at least 3 GB; on Linux it does not cover videos that are encoded on the graphics card), and cleanup on crash or cancellation. Source files are never modified, existing outputs are never overwritten, and incomplete temporary files are cleaned up.
- **Bilingual UI:** Full English and Turkish interface (`en` / `tr`) with instant switching and persistent settings.


## Current Platform Support

| Platform | Status | Notes |
|---|---|---|
| **Linux (`x86_64`)** | **Supported (v0.2.1)** | Tauri 2 + WebKitGTK (`libwebkit2gtk-4.1`), built on Ubuntu 22.04 (`glibc >= 2.35`). Packages: `.tar.gz`, `AppImage`, and `.deb`. |
| **Windows (`x86_64`)** | Preview (v0.2.1) | Unsigned installer and portable ZIP. Tested on Windows 11 with an NVIDIA card; see [Windows preview](#windows). |
| **macOS** | Not scheduled yet | Community contributions welcome. |

## Supported Formats & Capabilities

### Format Matrix

| Category | Input Formats | Output Formats | Compression / Special Features |
|---|---|---|---|
| **Images** | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/HEIF (8/10/12-bit), JPEG XL (JXL) | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, PDF | Target file size compression ("at most N MB"), transparency preservation, ICC/nclx → sRGB, PQ/HLG HDR → SDR tone mapping; animated GIFs stay animated when compressed or converted to WebP (very long or large ones become a still WebP, and the result says so); TIFF files keep all their pages (one PDF or a folder of pictures). ICO files can only become PNG, JPEG, WebP, BMP or GIF; HEIC cannot become ICO |
| **Vector** | SVG | PNG, JPEG, WebP, ICO, PDF (vector) | Resolution-aware rasterization & vector PDF export |
| **PDF** | PDF | PNG, JPEG, WebP (per-page folder), PDF (merge, reorder, rotate, delete or extract pages) | Scanned PDF size reduction (120 dpi floor; preserves selectable/OCR text, vectors, bookmarks; rejects digitally signed or encrypted PDFs to avoid breaking them) |
| **Audio** | MP3, WAV, FLAC, OGG (Vorbis/Opus), M4A/AAC, WhatsApp Opus voice notes | MP3, WAV, FLAC, OGG, M4A | Tags & cover art transferred only when *Keep location and device info* is on (advanced mode; WAV never gets tags, M4A never gets the cover); VBR `-V 2` MP3 with Xing/Info gapless frame & ID3v2.3 via dynamically loaded LAME 4.1 |
| **Video** | MP4, MOV, MKV, WebM, AVI, TS (MPEG-TS; `.ts`, `.mts`, `.m2ts`, `.m2t`) | MP4 (H.264), MOV, MKV, WebM (VP9+Opus), AVI, GIF, MP3, WAV, M4A, FLAC, OGG | Fast stream copy when codecs are container-compatible; text subtitles are carried over to MP4, MOV, MKV and WebM; optional H.264 GPU acceleration; HDR (PQ/HLG, Dolby Vision 8.x/7 base layer) → SDR BT.709 tone mapping |
| **Documents** | DOCX, XLSX, PPTX, ODT, ODS (also their templates and macro files) | PDF; EPUB from DOCX and ODT | Built-in converter; parts that could not be carried over or had to change are listed next to the result; e-book title, author, language, cover and chapters |
| **Subtitles** | SRT, WebVTT, ASS/SSA, plain text with times (YouTube transcripts, lyrics) | SRT, WebVTT, ASS, plain text | Output is always UTF-8; old encodings (such as Windows-1254) are recognised and broken Turkish letters repaired; repeated lines of YouTube captions and frame-by-frame ASS signs are joined |

### Conditional Features & Known Limitations

- **Stream copy vs. re-encoding:** Compatible H.264/HEVC streams in MP4, MOV, MKV and TS files are remuxed into MP4, MOV or MKV without quality loss when possible; incompatible streams (e.g., MPEG-4 Part 2 going to MP4) are re-encoded. Audio that MP4, MOV or MKV cannot hold becomes AAC, in stereo at most; WebM gets Opus and AVI gets AC-3.
- **TS files and TV recordings:** If a recording holds several channels, the one with the largest picture is taken. If a part of its own (usually an advert) was added to a downloaded film as a separate stream, in front of it or inside it, only the film is taken; an advert written into the film's own stream stays in the result. The result says when other channels, such parts, unreadable sound, teletext, or picture subtitles that do not fit into the new file were left out. Interlaced pictures are turned into whole frames when they are encoded again and stay as they are when they are copied. Encrypted broadcasts, AC-4 sound and AVS pictures cannot be decoded.
- **Large files:** If the source or the result is larger than about 256 MB, the index of an MP4 or MOV file stays at its end, so that the file is written to the disk only once. Players read that index as well.
- **GPU video acceleration (H.264):** Supported in *Settings → Performance → GPU acceleration (video)* with `Automatic` / `On` / `Off` modes. On Linux, Pathfinder probes hardware encoders in order **`NVENC → VAAPI → Vulkan → CPU`**, excludes software Vulkan devices and encodes one video at a time on the GPU. Other videos run on the CPU in parallel if Cisco's OpenH264 component is installed; without it they wait for the GPU and start on their own. `Automatic` uses the GPU for demanding videos, when the CPU is slow, or when the component is not installed. Pathfinder falls back to the CPU encoder (Cisco's OpenH264 component, if installed) if drivers are absent, a hardware encode fails mid-stream, or the card does not deliver its first frame within 45 seconds. WebM (VP9), AVI, and GIF always run on CPU.
- **H.264 on the CPU (Linux):** Encoding H.264 without a GPU uses Cisco's OpenH264 component. It is not included in the package; you can download it from Cisco in *Settings → Optional components* (about 0.6 MB, once). You can turn it off or remove it at any time. Stream copy, WebM, GIF, AVI, audio, and image conversions do not need it. *OpenH264 Video Codec provided by Cisco Systems, Inc.*
- **Documents:** The converter lays out the pages itself. Calibri, Cambria, Arial, Times New Roman and Courier New are replaced with fonts whose letters are exactly as wide (Carlito, Caladea, Liberation). Other fonts are replaced with a similar one, even if they are installed, and the result says so. Letters that the bundled fonts lack (for example Chinese or emoji) come from the fonts of your computer.
- **Not supported in documents:** the old binary formats (`.doc`, `.xls`, `.ppt`), password-protected files, and macros (they are ignored). Pictures that a document only links to are not downloaded. Embedded objects appear as the picture stored in the file. Excel and ODS files are not recalculated: cells show the values that were last saved. In Excel files, dates, numbers and currencies whose style is left to the computer are written the way Windows writes them for the computer's region (364 regions; international English for a region that is not in the list; formats changed by hand in Windows are not read). Excel and ODS files that do not name a paper size come out on A4 or US Letter, depending on the region. The numbers in Word and PowerPoint charts are written in the language of the document.
- **Page count measurement (0.2.0):** We tried 637 public documents of 2 to 44 pages in which Word had recorded its own page count. 586 came out with the same number of pages, 40 were off by one page and 11 by more. Some of these documents were also used during development.
- **E-books:** EPUB 3. Chapters are found from headings or from lines like "Chapter 1"; in the e-book settings you can split at page breaks added by hand instead. Books made from Word files were checked with EPUBCheck.
- **Subtitles:** If a file is in an old encoding, an extra button writes the same format again in UTF-8. Turkish letters that were already saved wrongly (`þarký`, `ÅŸarkÄ±`) are repaired as well. If an ASS file uses several styles or places text by hand, the lost styling is noted next to the result, as are lines without a time; the font and colour of a file with a single style are dropped without a note. Rename a lyrics file (`.lrc`) to `.txt` first. Subtitles inside a video cannot be saved as a separate file.
- **PDF pages:** Bookmarks, links and form values are kept. The signature of a signed PDF is not valid in the new file; Pathfinder says so before you save. Encrypted PDFs cannot be edited.
- **GIF from video:** Only the first 30 seconds are used, at up to 15 frames per second and 640 pixels on the longer side.
- **HDR & colour:** 10-bit PQ/HLG images, and HDR videos that are re-encoded, are tone-mapped to SDR BT.709 / sRGB. Video that is copied into MP4, MOV or MKV without being re-encoded stays HDR. Dolby Vision Profile 5 (proprietary IPTPQc2 without SDR/HDR10 base layer) is not supported.
- **PDF compression:** Targets scanned page images only (`120 dpi` minimum floor with quality floor `>= 50`). Purely vector/text PDFs that cannot shrink to the requested byte limit return a clear `cannotReach` error without modifying the source. Digitally signed (`signed`) and encrypted (`encrypted`) PDFs are rejected intentionally.
- **Window minimum size:** Minimum window dimensions are `520 × 420` CSS px (`tauri.conf.json`).
- **Unsigned packages & provenance:** v0.2.1 packages are **not** code-signed or PGP-signed. `SHA256SUMS.txt` verifies file integrity against corruption, not cryptographic publisher identity. Signed releases (GitHub Artifact Attestations / Cosign or release PGP signatures) are planned for a future release.

## Installation (Linux `x86_64`, `glibc >= 2.35`)

Download the packages from the [v0.2.1 release](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.1).

<a id="requirements"></a>

### Bundled vs. System Runtime Libraries

- **Bundled in every package:** `pathfinder`, `pf-ffmpeg`, `libmp3lame.so.0`, collected notices (`licenses/app/`, `licenses/ffmpeg/`, `licenses/lame/`, `licenses/openh264/`, plus `licenses/appimage/` in the AppImage), `THIRD_PARTY_LICENSES.md`, and `SOURCE-OFFER.txt`.
- **Optional, not bundled:** Cisco's OpenH264 component for H.264 CPU encoding (downloaded from Cisco only after you confirm, in *Settings* or in the message that appears when a conversion needs it).
- **Required from your Linux OS (not bundled):** `glibc >= 2.35`, `libgtk-3`, `libwebkit2gtk-4.1`, and standard desktop libraries (preinstalled on most GTK desktops; resolved automatically by `.deb`). Direct `AppImage` mounting additionally requires FUSE 3 (`/dev/fuse` + `fusermount3`); without FUSE, use `--appimage-extract-and-run`.

### 1. Verify Checksums

Download the package and `SHA256SUMS.txt` and check file integrity:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```

> Note: `SHA256SUMS.txt` verifies integrity against corruption; v0.2.1 packages are unsigned.

### 2. Debian / Ubuntu (`.deb`)

```sh
# Install (Ubuntu 22.04+, Debian 12+)
sudo apt update
sudo apt install ./pathfinder_0.2.1_amd64.deb

# Launch from your application menu or terminal
pathfinder

# Upgrade: install the file of the new version with the same command
sudo apt install ./pathfinder_0.2.1_amd64.deb

# Uninstall (preserves your settings under ~/.local/share/pathfinder)
sudo apt remove pathfinder
```

### 3. AppImage (`.AppImage`)

Requires FUSE 3 (`/dev/fuse` + `fusermount3`) for direct execution, or works without FUSE via `--appimage-extract-and-run`:

```sh
chmod +x pathfinder-0.2.1-linux-x86_64.AppImage

# Direct run (FUSE)
./pathfinder-0.2.1-linux-x86_64.AppImage

# Run in environments without FUSE (e.g., containers)
./pathfinder-0.2.1-linux-x86_64.AppImage --appimage-extract-and-run
```

To upgrade, replace the `.AppImage` file. To uninstall, delete the `.AppImage` file (your user settings remain in `~/.local/share/pathfinder`).

### 4. Portable Archive (`.tar.gz`)

```sh
tar -xzf pathfinder-0.2.1-linux-x86_64.tar.gz
./pathfinder-0.2.1-linux-x86_64/pathfinder
```

Keep `pathfinder`, `pf-ffmpeg`, and `libmp3lame.so.0` in the same directory. To upgrade or uninstall, replace or remove the extracted folder.

<a id="windows"></a>

## Windows Preview (`x64`)

- **Files:** `Pathfinder-0.2.1-windows-x64-setup.exe` installs for the current user without administrator rights. `Pathfinder-0.2.1-windows-x64-portable.zip` runs from its folder.
- **Unsigned:** Windows may warn about an unknown publisher. Compare the SHA-256 value first: `Get-FileHash .\Pathfinder-0.2.1-windows-x64-setup.exe`.
- **Smart App Control:** If it is on in Windows 11, an unsigned app may not run, and Windows offers no way to make an exception for one app. We do not recommend turning it off.
- **WebView2:** The interface uses Microsoft's WebView2 runtime, which is part of Windows 11. If it is missing, the installer downloads it from Microsoft; the portable ZIP does not.
- **H.264:** Uses NVENC or Vulkan on the graphics card, otherwise the encoder that is part of Windows. Cisco's OpenH264 component is not used. If the card is busy, other videos run on the CPU. Windows "N" editions need Microsoft's Media Feature Pack.
- **Updating:** If the installer finds an older version, it first opens its uninstaller: choose *Uninstall*, then *Close*. Your settings stay.
- **Not tested yet:** installing on a computer that never had Pathfinder, Windows 10, AMD and Intel graphics cards, "N" editions, and computers without WebView2.

<a id="build"></a>

## Building from Source (Linux `x86_64`)

### Prerequisites (Build Machine Only)

- Rust `stable` (with `rustfmt` and `clippy`)
- Node.js `22.22.2+` or `24.15+`, and `npm`
- Python 3
- C/C++ toolchain (`gcc`, `g++`, `make`), `pkg-config`, `nasm`, `cmake`, `patch`, `bzip2`, `xz`, `gpg`, `gpgv`, `curl`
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
crates/pf-convert/    Image (raster/HEIC/AVIF/JXL/SVG/colour), PDF in/out/compress, Audio (symphonia/FLAC/Vorbis/WAV/LAME dlopen), Video (pf-ffmpeg + GPU), subtitles
crates/pf-office/     Reads Word, Excel, PowerPoint, ODT and ODS; lays out pages (Typst); writes PDF and EPUB
crates/pf-store/      Persistent settings, profiles, and format usage ranking
src-tauri/            Tauri 2 commands, worker supervisor (--pf-worker), job concurrency limiter, system scan, support link allowlist, optional component download (--pf-component)
vendor/typst-layout/  A copy of Typst's layout code, adapted to Office rules (PATHFINDER.md)
src/                  React 19 + TypeScript + Tailwind v4 frontend (i18n: en, tr)
scripts/              Reproducible pf-ffmpeg & LAME 4.1 builds, license generator, check.sh, Linux packager
```

- **Dependency & license hygiene:** Whenever Rust (`Cargo.lock`) or npm (`package-lock.json`) dependencies change, run `python3 scripts/gen-licenses.py --write`. `scripts/check.sh` fails if `THIRD_PARTY_LICENSES.md` is stale.
- **Benchmarking:** Keep large temporary videos and outputs in RAM (`tmpfs`, e.g., `/dev/shm/`) to avoid SSD wear, run warmups plus repeated trials, and separate worker RSS, `pf-ffmpeg` RSS, combined concurrent RSS, and VRAM.

## Security & Privacy

- Your files stay on your computer. The WebView is restricted (`default-src 'self'`, `connect-src ipc: http://ipc.localhost`) and does not hold `opener:allow-open-url`.
- The only network code downloads Cisco's OpenH264 component on Linux, in a separate process, only from `ciscobinary.openh264.org`, and only after you confirm. The UI process, conversion workers, and `pf-ffmpeg` never use the network.
- `pf-ffmpeg` is compiled with `--disable-network` and only `file` / `pipe` protocols enabled.
- **Metadata is removed by default.** Unless you turn on *Keep location and device info* (advanced mode), outputs carry none of the following: photo EXIF (GPS location, camera/phone model, capture date, embedded thumbnail), XMP and IPTC; PNG/WebP text chunks; video container and per-stream tags (location, device, dates, titles, handler names, timecode); records that a camera wrote into an H.264 or HEVC picture stream (recording date, position, model); audio tags and cover art; PDF document info, XMP and the EXIF of embedded JPEGs when compressing a PDF or saving from the page editor. A PDF made from an Office document does not carry the document's author or title. An e-book carries its title. It carries an author only if you opened the e-book settings: the name you typed for an earlier book or, if there is none, the author stored in the document is filled in there and goes into the book unless you clear it. Technical fields needed for correct playback or display stay (orientation is applied to the pixels, colour profile converted to sRGB, audio channel layout, stream language, chapter times and titles). This is not anonymisation: what is visible or audible in the content itself is not changed.
- See [SECURITY.md](../SECURITY.md) for reporting vulnerabilities privately.

## Contributing & Roadmap

- Contributions are welcome! Read [CONTRIBUTING.md](../CONTRIBUTING.md) and [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md).
- See [CHANGELOG.md](../CHANGELOG.md) for release history and [ROADMAP.md](../ROADMAP.md) for upcoming plans (code signing, Flatpak/AUR/winget, compressing videos).

## Licensing

- **Pathfinder source code:** Dual-licensed under **MIT** ([LICENSE-MIT](../LICENSE-MIT)) or **Apache-2.0** ([LICENSE-APACHE](../LICENSE-APACHE)), at your option.
- **Main `pathfinder` binary:** Contains zero GPL/AGPL dependencies and zero statically linked LGPL code. Statically linked Rust crates (including 21 `MPL-2.0` Linux runtime crates) and bundled frontend packages (React, React DOM, IBM Plex Sans under `OFL-1.1`, i18next, Tauri packages) are indexed in `licenses/app/INDEX.md`.
- **Bundled sidecar, shared library & AppImage runtime:**
  - `pf-ffmpeg` (standalone sidecar process): built from FFmpeg 9.1 with 29 fixes from the FFmpeg project that are not in a release yet ([`scripts/ffmpeg/patches`](../scripts/ffmpeg/patches); **LGPL-2.1-or-later**, without `--enable-gpl` or `--enable-nonfree`) and BSD/MIT/Zlib codec libraries. The Windows build also contains one small change of our own in `libavcodec/mf_utils.h`. See [docs/ffmpeg.md](ffmpeg.md) and `licenses/ffmpeg/buildconf.txt` in binary packages. `pf-ffmpeg` contains no OpenH264 code: only the OpenH264 C API headers (**BSD-2-Clause**) are compiled into Pathfinder's own small loader.
  - Cisco's OpenH264 binary (optional, **not distributed**): downloaded by you, from Cisco, in *Settings*. Cisco's [binary license](https://www.openh264.org/BINARY_LICENSE.txt) applies to it (full text in the app and in `licenses/openh264/`). Cisco's H.264 patent license covers only Cisco's binary; see [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md) for the other formats.
  - `libmp3lame.so.0` (dynamically loaded shared library via `dlopen`): built from unmodified LAME 4.1 (**LGPL-2.0-or-later**); users can replace it with any compatible build.
  - `AppImage` runtime: AppImage `type2-runtime` 20251108 (**MIT**, `Copyright (c) 2004-23 probonopd`) statically linked with `libfuse 3.15.0` (**LGPL-2.1-only**), `squashfuse 0.5.2` (`BSD-2-Clause`), `musl 1.2.5` (`MIT`), `zstd` (`BSD-3-Clause`), `zlib 1.4` (`Zlib`), and `mimalloc` (`MIT`). Full verbatim notices ship under `licenses/appimage/`.
- **Corresponding source & offline rebuilds:** Binary packages are accompanied by `pathfinder-0.2.1-corresponding-source.tar.gz` (pinned FFmpeg 9.1, LAME 4.1, codec/header tarballs with GPG signatures, AppImage `type2-runtime` + `libfuse 3.15.0` + `squashfuse 0.5.2` sources, and all 21 Linux runtime `MPL-2.0` `.crate` archives) supporting offline FFmpeg and LAME builds via `PF_OFFLINE=1`. The upstream AppImage runtime build requires network access.
- Complete 7-bucket dependency inventory: [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).
