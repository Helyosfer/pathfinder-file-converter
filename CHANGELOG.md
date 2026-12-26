# Changelog

All notable changes to Pathfinder File Converter will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.1] - 2026-12-26

Subtitles, TS videos, Excel files that follow your region, and many fixes for video. Linux `x86_64` and a Windows `x64` preview, as before.

### Added
- **Subtitles.** SRT, WebVTT and ASS/SSA files can be converted into each other and into plain text. A text with times, such as a YouTube transcript or song lyrics, becomes subtitles.
- **Broken letters in old subtitles are repaired.** Files saved in an old encoding, as many Turkish subtitles are, get an extra button that writes the same format in UTF-8. Letters that were already saved wrongly (`þarký`, `ÅŸarkÄ±`) are put right as well.
- **TS videos.** Downloaded films, TV recordings and the videos of older cameras (`.ts`, `.mts`, `.m2ts`), which many players and phones do not open, can be converted. With the usual H.264 picture inside they become MP4 within seconds and the picture stays exactly as it was. If a recording holds several TV channels, the one with the largest picture is taken; if an advert was put in front of a downloaded film as a separate stream, only the film is taken. The result says so in both cases.

### Changed
- **Excel files follow the region of your computer.** Excel leaves the order of dates, the decimal comma, the currency and often the paper size to the computer. Pathfinder knew only Turkey and the United States; it now writes them the way Windows does in 362 more regions, so files come out on A4 in Germany or the United Kingdom and a date reads 04.01.2027 or 04/01/2027.
- **Charts in Word and PowerPoint files** write their numbers in the language of the document.
- **The folder in the empty window** stays purple on every tab. Only the sheets in it take the colour of the file type.

### Fixed
- **The date and place of a recording no longer hide in the picture.** The cameras behind `.mts` videos write the recording date, the model and sometimes the GPS position into the picture stream itself; some dashcams do the same with driving data. All of it stayed there when the picture was copied without compressing it again. Pathfinder now removes them from H.264 and HEVC videos, unless *Keep location and device info* is on.
- **Videos no longer name your hardware.** When a video was encoded on an AMD or Intel graphics card, the encoder wrote the model of the card or processor, the driver and, on Linux, the version of the kernel into the file. This affected all earlier versions.
- **Dates in some Japanese, Chinese and Korean Excel files** were printed as plain numbers such as 46763, or with the letters `aaa` instead of the day of the week.
- **No more needless font warnings.** A Word document could be reported as using a missing font that only its empty lines had.
- **A video without sound no longer offers MP3 first.** Sound formats now come last for such a video; before, the first button could only end with an error.
- **No more comb-like stripes** around moving things when a TV recording or the video of an older camera has to be encoded again.
- **A converted video could lack its picture or its sound** without a word. It happened with a few recordings that do not mark where playback can start.
- **A GIF made from a paused recording stays within 30 seconds.** If a screen recording had stood still for minutes, the GIF was minutes long, and a damaged recording could fill the memory of the whole computer.
- **The memory limit now covers videos on Linux too**, except for those encoded on the graphics card.
- **Videos larger than 256 MB are written to the disk once.** They used to be written twice when the result was MP4 or MOV, which took longer and could stop the work at the very end on a slow disk.
- **One damaged piece of sound no longer makes the picture be encoded again.** Only the sound is.
- **Sound that starts later than the picture stays in step in AVI.** It used to start at once.
- **A graphics card that never answers no longer stops the work.** After 45 seconds it goes on with the processor (on Linux with Cisco's component, as before). The drivers of AMD cards on Linux could hang on some 60 fps videos (720p, for example); Pathfinder now avoids most of the cases that were found, and the time limit covers the rest.
- **The result says when the sound could not be read,** when surround sound was reduced to fewer channels, and when the title, artist and other song details were not written.
- **Song details survive the way from OGG to M4A** when *Keep location and device info* is on. They were lost without a word.
- **Detailed photos stay sharp when they are shrunk to a small size.** A photo full of coloured edges, such as leaves against the sky, could end up as small as 480 × 320. Pathfinder now compares the possible results at screen size and keeps the one that looks closest to the original.

## [0.2.0] - 2026-12-25

Office documents, e-books and PDF pages. Linux `x86_64` and a Windows `x64` preview, as before.

### Added
- **Office documents.** Word, Excel, PowerPoint and OpenDocument (ODT, ODS) files, including templates and macro files, can be converted to PDF. The converter is part of Pathfinder: nothing else has to be installed and no other program is started. The result does not depend on the fonts of your computer, except for letters that Pathfinder's own fonts lack (such as Chinese or emoji). In Excel files, dates and numbers whose style is left to the computer are written in Turkish style if the region is Turkey and in US style elsewhere; the same goes for a paper size that the file does not name (A4 or US Letter). Parts that could not be carried over or had to change are listed next to the result. The old binary formats (.doc, .xls, .ppt) and password-protected files are not supported.
- **E-books.** Word and ODT files can be saved as EPUB. Title, author, language, cover picture and the way the book is split into chapters can be set in a small window that shows the chapters it found.
- **PDF pages.** Merge PDFs, reorder, rotate and remove pages, save every page on its own or take out selected pages. Bookmarks, links and form values are kept; the original files are not changed.
- **Text subtitles stay with the video** when it is converted to MP4, MOV, MKV or WebM.
- **Animated GIFs keep their animation** when they are compressed or converted to WebP. Very long or very large ones are turned into a single-frame WebP; the result says so.
- **Fax (G3) and palette TIFF files**, and grey ones with transparency, can be opened.
- **A more colourful interface.** Every file type has its own colour. In Settings you can choose between three looks: Folders (the default), Dial and Plain.

### Changed
- **The result says what did not make it.** Pathfinder now lists it when only the first frame of an animation, only the first sound track or only a part of a long video could be used, or when subtitles or a cover picture had to be left out.
- **Screen recordings convert faster on NVIDIA cards.** The NVENC preset is now p4. In tests with synthetic clips, screen recordings and text encoded 56-77% faster; other videos took about the same time, with almost the same quality.
- **Closing the window stops running jobs properly** and removes their unfinished files before the program ends.
- **Turkish:** the setting that copies location and device details to the output now says so in its name. The file picker no longer shows an English filter name on Windows.

### Fixed
- **Scanned TIFF files no longer lose pages.** Only the first page of a TIFF with several pages was converted, without a word about the others. All pages now go into one PDF, or into a folder of pictures, and scans keep their real paper size.
- **An animated GIF is no longer turned into a still picture** when it is compressed.
- **Shrinking a picture never makes it bigger.** If it cannot get smaller, Pathfinder says so and leaves it alone.
- **Windows:** *Delete the application data* in the uninstaller now also removes Pathfinder's own settings and usage counts.
- **Drawings (SVG) are no longer offered for compression.** It always ended with an error. A profile with a size limit now leaves them alone.
- **Profiles offer only document targets that exist** (PDF and EPUB).
- **In a very narrow window** there is no second scroll bar any more, and the buttons for all files no longer slide under the section tab.

### Security
- **The conversion process can use at most three quarters of the computer's memory,** or 3 GB if that is more. A damaged or malicious picture, PDF or document now ends with a clear message instead of freezing the computer. On Linux the limit does not cover `pf-ffmpeg`, which handles videos.

## [0.1.0] - 2026-12-23

First packaged release: `.AppImage`, `.deb` and `.tar.gz` for Linux `x86_64`, and a Windows `x64` preview.

### Added
- **Windows preview:** an installer that does not need administrator rights and a portable ZIP, both unsigned. H.264 encoding uses the graphics card (NVENC or Vulkan) or the encoder that is part of Windows, so the OpenH264 component is neither needed nor offered. The interface uses Microsoft's WebView2.

### Fixed
- **Videos no longer ask for the OpenH264 component just because the graphics card is busy.** Hardware encoding still handles one video at a time. Without the component, other videos that need the card now wait for their turn, show that they are waiting, can be cancelled, and continue on their own. A busy card, an unusable lock file, a missing card and a real encoder failure are now reported separately.
- **A graphics card in use by another Pathfinder window at first launch is no longer remembered as missing.**
- **Very large images no longer fail when converted to AVIF or GIF.** Encoding a 108-megapixel image to AVIF took longer than the two-minute limit for unresponsive jobs and was stopped. AVIF encoding now uses all processor cores and is about ten times faster with identical output, and long image encodes report that they are still running.
- **Automatic mode uses the graphics card when the OpenH264 component is missing.** Light videos were left to the processor, which cannot encode H.264 without the component, so Pathfinder asked for the download while a working card was idle.
- **A setting that could not be saved no longer looks saved.** With a full disk or a read-only settings folder, *Keep location and device info* could appear off while location data was still copied to the output. Pathfinder now shows the setting that is in effect and says that saving failed.
- **A profile's size limit no longer shrinks when its field is only clicked.** A limit of 1000 MB could turn into 1 MB.
- **Profiles no longer start conversions that cannot succeed.** Images are skipped, with a note in the editor, when a size limit is combined with a target that does not support one.

### Security
- **FFmpeg 9.1 now carries 29 fixes from the FFmpeg project that are not in a release yet,** including CVE-2026-156415 and CVE-2026-125243.

### Changed
- **Metadata removal now covers audio, video streams and PDF compression.** With *Keep location and device info* off (the default), audio tags and cover art, per-stream video tags (titles, handler names, timecode) and, when compressing a PDF, its document info, XMP and the EXIF of embedded JPEGs are no longer copied. Audio channel layout, stream language and chapter titles are kept. Turn the option on in advanced mode to keep tags.

## Source preview - 2026-12-20

Initial public Linux `x86_64` source; no packages were published.

### Added
- **Local-first desktop app:** Tauri 2 + React 19 + TypeScript + Rust workspace with zero automatic network access, strict CSP, and per-job `--pf-worker` subprocess isolation.
- **Image conversions & compression:** PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/HEIF (8/10/12-bit), JPEG XL (JXL), and SVG → raster/vector PDF; ICC/nclx → sRGB color handling; PQ/HLG HDR → SDR tone mapping; target byte-size compression ("at most N MB").
- **PDF conversions & compression:** Per-page PNG/JPEG/WebP export; scanned PDF compression down to a 120 dpi floor preserving selectable/OCR text, vectors, and bookmarks; profile byte-limit support; intentional rejection of signed (`signed`) and encrypted (`encrypted`) PDFs.
- **Audio conversions:** MP3, WAV, FLAC, OGG (Vorbis/Opus), M4A/AAC, and WhatsApp Opus voice notes with metadata & cover art transfer; dynamically loaded LAME 4.1 (`libmp3lame.so.0`) with VBR `-V 2`, Xing/Info gapless frame, and ID3v2.3 tags.
- **Video conversions & audio extraction:** MP4 (H.264), MOV, MKV, WebM (VP9+Opus), AVI, GIF, plus MP3, WAV, M4A, FLAC, and OGG audio extraction (including 5.1 surround handling and silent-video `noAudio` detection); HDR PQ/HLG/Dolby Vision base-layer → SDR BT.709 tone mapping.
- **Optional H.264 GPU acceleration (Linux):** Hardware probe (`NVENC → VAAPI → Vulkan → CPU`), single active GPU slot with concurrent CPU batching, `Automatic` / `On` / `Off` selector, NVENC memory tuning (`surfaces=8`, `bf=1` at 3840×2160 pixels or more, `bf=2` below), and silent fallback to CPU on missing drivers or mid-stream errors.
- **Settings, profiles & i18n:** First-run system scan, reusable conversion profiles, About & support section with allowlisted browser-only links (`releases`, `issues`, `licenses`), and full English + Turkish UI.
- **Packaging, licensing & verification:** Automated 7-bucket dependency classifier (`scripts/gen-licenses.py`) with SPDX expression parsing and verbatim notice collection (React, IBM Plex Sans OFL-1.1, Rust crates, FFmpeg, LAME, and AppImage `type2-runtime 20251108` + statically linked runtime libraries); Ubuntu 22.04 (`glibc >= 2.35`) `.tar.gz`, `AppImage`, `.deb`, `-licenses.tar.gz`, and `-corresponding-source.tar.gz` packaging with `PF_OFFLINE=1` offline rebuild support; automated `scripts/verify-linux-packages.py` release gate with negative self-tests.
- **Optional OpenH264 component (H.264 CPU encoding):** Cisco's official OpenH264 2.7.0 binary can be downloaded in *Settings → Optional components*, only on request, directly from `ciscobinary.openh264.org`, in a separate `--pf-component` process; it is verified against built-in SHA-256 values, can be turned off or removed, and Cisco's binary license is shown in full. Conversions remain local; the UI process, workers and `pf-ffmpeg` have no network access. Conversions that need H.264 CPU encoding without the component report a clear "component needed" state instead of failing silently.
- **OpenH264 package gates:** `scripts/verify-linux-packages.py` rejects any package that contains Cisco's binary (by name, SONAME, SHA-256, inside `.bz2` or nested source archives) or OpenH264 encoder code, a `pf-ffmpeg` linked to `libopenh264` or with network/extra protocols enabled, a missing Cisco `BINARY_LICENSE`, and any download address in the app other than the pinned Cisco URL (`--self-test-gates` runs the gate self-tests without packages).

### Changed
- **`pf-ffmpeg` no longer contains OpenH264:** Instead of a statically linked OpenH264 build, `pf-ffmpeg` contains a small Pathfinder loader (`scripts/ffmpeg/openh264-shim/pf_openh264.c`, MIT OR Apache-2.0) compiled against the OpenH264 C API headers (BSD-2-Clause). The `libopenh264` decoder is disabled; H.264 decoding uses FFmpeg's built-in decoder. Packages, license bundle and corresponding source were updated accordingly (`licenses/openh264/`).
