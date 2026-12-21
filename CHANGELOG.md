# Changelog

All notable changes to Pathfinder File Converter will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-20

Initial public Linux `x86_64` release candidate.

### Added
- **Local-first desktop app:** Tauri 2 + React 19 + TypeScript + Rust workspace with zero automatic network access, strict CSP, and per-job `--pf-worker` subprocess isolation.
- **Image conversions & compression:** PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/HEIF (8/10/12-bit), JPEG XL (JXL), and SVG → raster/vector PDF; ICC/nclx → sRGB color handling; PQ/HLG HDR → SDR tone mapping; target byte-size compression ("at most N MB").
- **PDF conversions & compression:** Per-page PNG/JPEG/WebP export; scanned PDF compression down to a 120 dpi floor preserving selectable/OCR text, vectors, and bookmarks; profile byte-limit support; intentional rejection of signed (`signed`) and encrypted (`encrypted`) PDFs.
- **Audio conversions:** MP3, WAV, FLAC, OGG (Vorbis/Opus), M4A/AAC, and WhatsApp Opus voice notes with metadata & cover art transfer; dynamically loaded LAME 4.1 (`libmp3lame.so.0`) with VBR `-V 2`, Xing/Info gapless frame, and ID3v2.3 tags.
- **Video conversions & audio extraction:** MP4 (H.264), MOV, MKV, WebM (VP9+Opus), AVI, GIF, plus MP3, WAV, M4A, FLAC, and OGG audio extraction (including 5.1 surround handling and silent-video `noAudio` detection); HDR PQ/HLG/Dolby Vision base-layer → SDR BT.709 tone mapping.
- **Optional H.264 GPU acceleration (Linux):** Hardware probe (`NVENC → VAAPI → Vulkan → CPU`), single active GPU slot with concurrent CPU batching, `Automatic` / `On` / `Off` selector, NVENC memory tuning (`surfaces=8`, `bf=1` at 3840×2160 pixels or more, `bf=2` below), and silent fallback to CPU on missing drivers or mid-stream errors.
- **Settings, profiles & i18n:** First-run system scan, reusable conversion profiles, About & support section with allowlisted browser-only links (`releases`, `issues`, `licenses`), and full English + Turkish UI.
- **Packaging, licensing & verification:** Automated 7-bucket dependency classifier (`scripts/gen-licenses.py`) with SPDX expression parsing and verbatim notice collection (React, IBM Plex Sans OFL-1.1, Rust crates, FFmpeg, LAME, and AppImage `type2-runtime 20251108` + statically linked runtime libraries); Ubuntu 22.04 (`glibc >= 2.35`) `.tar.gz`, `AppImage`, `.deb`, `-licenses.tar.gz`, and `-corresponding-source.tar.gz` packaging with `PF_OFFLINE=1` offline rebuild support; automated `scripts/verify-linux-packages.py` release gate with 9 negative self-tests.
