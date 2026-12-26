# Roadmap / Yol Haritası

## v0.1 (Released — Linux `x86_64`, Windows `x64` preview)
- Local-first offline desktop converter for Linux (`x86_64`, Ubuntu 22.04 / `glibc >= 2.35`).
- `.tar.gz`, `AppImage`, `.deb`, verbatim license bundle, and offline-rebuildable corresponding-source archive with bundled `pf-ffmpeg` and dynamically loaded `libmp3lame.so.0`.
- Windows `x64` preview: unsigned installer and portable ZIP.
- Images (including HEIC/AVIF/JXL/HDR), SVG, scanned PDF compression (120 dpi floor), Audio, and Video (with optional NVENC/VAAPI/Vulkan H.264 acceleration).

## v0.2 (Current — Linux `x86_64`, Windows `x64` preview)
- **Office documents to PDF:** Word, Excel, PowerPoint, ODT and ODS, with a converter that is part of Pathfinder.
- **E-books:** Word and ODT to EPUB, with title, author, language, cover and chapters.
- **PDF pages:** merge, reorder, rotate, remove and take out pages.
- **Three looks** for the interface, with a colour for every file type.
- **Subtitles (0.2.1):** SRT, WebVTT, ASS and texts with times, converted into each other, with old encodings repaired.
- **TS videos (0.2.1):** downloaded films, TV recordings and the videos of older cameras.
- **Excel files (0.2.1)** that follow the region of the computer.

## Next
- **Windows beyond the preview:** testing on Windows 10, AMD and Intel graphics cards, and Windows "N" editions, and code signing for the installer.
- **Release signing & provenance:** GitHub Artifact Attestations (Sigstore/Cosign) or release PGP signing for published binaries and checksums.
- **Additional Linux distribution channels:** Flatpak (Flathub), AUR package, and verified desktop packaging refinements.
- **Office documents:** closer results for rare content (text effects, SmartArt without a stored drawing, old OpenDocument pictures) and opening password-protected files.
- **Compressing videos** to a size limit.
- **Real-world mobile sample matrix expansion:** Additional edge-case coverage from real smartphone HEIC, vertical HLG/Dolby Vision videos, and WhatsApp media.

## Later
- **Windows package manager (`winget`)** and optional macOS evaluation.
- **Dedicated support/security email channel** once verified and enabled.
