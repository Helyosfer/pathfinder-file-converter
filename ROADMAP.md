# Roadmap / Yol Haritası

## v0.1 (Current Pre-Release — Linux `x86_64`)
- Local-first offline desktop converter for Linux (`x86_64`, Ubuntu 22.04 / `glibc >= 2.35`).
- `.tar.gz`, `AppImage`, `.deb`, verbatim license bundle, and offline-rebuildable corresponding-source archive with bundled `pf-ffmpeg` and dynamically loaded `libmp3lame.so.0`.
- Images (including HEIC/AVIF/JXL/HDR), SVG, scanned PDF compression (120 dpi floor), Audio, and Video (with optional NVENC/VAAPI/Vulkan H.264 acceleration).

## v0.2 (Planned)
- **Windows `x86_64` support:** `x86_64-pc-windows-msvc` release build, `pf-ffmpeg.exe` & `libmp3lame.dll` reproducible Windows build pipeline, Windows Job Object worker/ffmpeg lifecycle binding, and hardware H.264 paths (NVENC / D3D11VA / MediaFoundation evaluation). Initial installer (`NSIS .exe`) will be unsigned unless code signing is introduced later.
- **Release signing & provenance:** GitHub Artifact Attestations (Sigstore/Cosign) or release PGP signing for published binaries and checksums.
- **Additional Linux distribution channels:** Flatpak (Flathub), AUR package, and verified desktop packaging refinements.
- **Real-world mobile sample matrix expansion:** Additional edge-case coverage from real smartphone HEIC, vertical HLG/Dolby Vision videos, and WhatsApp media.

## v0.3 / V2 (Future)
- **Office document conversion:** Local DOCX / XLSX / PPTX / ODT conversion (deferred from v0.1 to keep bundle size, security surface, and offline reliability manageable).
- **Windows package manager (`winget`)** and optional macOS evaluation.
- **Dedicated support/security email channel** once verified and enabled.
