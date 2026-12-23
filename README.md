# Pathfinder File Converter

**English** · [Türkçe](README.tr.md)

**A private file converter for your desktop.** Convert images, videos, audio and PDFs without uploading them anywhere. There is no account and no telemetry, and location and device details are left out of converted files by default.

[**Download v0.1.0**](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.1.0) · [Visual tour](docs/tour.md) · [Technical guide](docs/guide.md) · [Security](SECURITY.md)

| Linux | Windows (preview) |
|---|---|
| ![Pathfinder on Linux with converted files](docs/screenshots/linux-main-en.png) | ![Pathfinder on Windows with converted files](docs/screenshots/windows-main-en.png) |

## Why it exists

Online converters ask you to upload the file first. That is a poor fit for contracts, medical scans, family photos or unreleased work. Pathfinder does the same job on your own computer.

## What you can do

- Turn HEIC photos into JPGs, or save a photo as a PDF.
- Save the audio of a video as an MP3, or turn a clip into a GIF.
- Export PDF pages as images, or shrink a scanned PDF for an email attachment.
- Set a size limit for an image or a scanned PDF and let Pathfinder look for the best quality that fits.

Drop files into the window, click a format, and find the result next to the original. The original is never changed or overwritten.

| Type | Reads | Writes |
|---|---|---|
| Images | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC, JPEG XL, SVG | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, PDF |
| Video | MP4, MOV, MKV, WebM, AVI | MP4, MOV, MKV, WebM, AVI, GIF, or audio only |
| Audio | MP3, WAV, FLAC, OGG, M4A, voice messages | MP3, WAV, FLAC, OGG, M4A |
| PDF | PDF | PNG, JPEG, WebP, or a smaller PDF |

Not every input can become every output; the app shows the choices for each file. Office documents are not supported yet.

## Privacy and security

![The setting that controls location and device info is off by default](docs/screenshots/linux-privacy-en.png)

| What Pathfinder does | How you can check it |
|---|---|
| **Converts on your computer.** No uploads, accounts, telemetry, crash reports or update checks. | The only network code is [`net.rs`](src-tauri/src/components/net.rs), described below. |
| **Keeps the video engine offline.** The bundled FFmpeg is built without network support. | Run `pf-ffmpeg -protocols`: it lists only `file` and `pipe`. |
| **Leaves metadata out by default.** Location, device, dates and other tags are not copied to the output. Track languages and chapter titles stay. | Convert a photo and inspect the result with a tool such as ExifTool. |
| **Handles each file in a separate process.** A damaged file that crashes or hangs the converter does not take the app down. | See [`worker.rs`](src-tauri/src/worker.rs). |
| **Protects your originals.** Existing files are never overwritten, and unfinished output is cleaned up. | See [`write.rs`](crates/pf-convert/src/write.rs). |

**The one download.** On Linux, some MP4, MOV and MKV conversions need Cisco's free OpenH264 component. Pathfinder asks first, downloads it once from Cisco (about 0.6 MB), and checks it against a built-in SHA-256 value. Your files are never part of that request. Windows uses the video encoder that comes with the system instead.

**What we do not claim:**

- Pathfinder has not had an independent security audit.
- Separate processes contain crashes, but they are not a full sandbox: they run with your user's file permissions.
- Removing metadata is not anonymisation. Faces, voices and text inside the content stay as they are.
- v0.1.0 packages are not signed. `SHA256SUMS.txt` detects a damaged download, but does not prove who published it.
- On Windows, the interface uses Microsoft's WebView2 runtime. Microsoft updates it separately, under its own privacy terms, and the installer downloads it if it is missing.

Found a problem? Please [report it privately](SECURITY.md).

## Install

Get the files from the [v0.1.0 release](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.1.0).

| System | File | How |
|---|---|---|
| Most Linux desktops | `pathfinder-0.1.0-linux-x86_64.AppImage` | Make it executable, then open it |
| Ubuntu 22.04+, Debian 12+ | `pathfinder_0.1.0_amd64.deb` | `sudo apt install ./pathfinder_0.1.0_amd64.deb` |
| Linux, no installation | `pathfinder-0.1.0-linux-x86_64.tar.gz` | Unpack it and run `pathfinder` |
| Windows 11 (preview) | `Pathfinder-0.1.0-windows-x64-setup.exe` | Run it; administrator rights are not needed |
| Windows 11, no installation (preview) | `Pathfinder-0.1.0-windows-x64-portable.zip` | Unpack it and run `Pathfinder.exe` |

The Linux packages use WebKitGTK 4.1 and GTK 3 from your system and need glibc 2.35 or newer. The `.deb` installs what is missing; for the AppImage and the archive, [see the guide](docs/guide.md#requirements).

To check a download on Linux, run this in the same folder:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```

**Windows preview.** The packages are not signed, so Windows may say that it protected your PC or that the publisher is unknown. Continue only if you downloaded the file from this repository and its checksum matches. If Smart App Control is on in Windows 11, Pathfinder may not run at all. We do not recommend turning that protection off; use the Linux packages or wait for a signed version. The preview was tested on Windows 11, not on Windows 10.

**Tested on:** Arch Linux with an NVIDIA RTX 5060 Laptop GPU and Windows 11 with an NVIDIA RTX 4070 SUPER. The `.deb` was installed and its converters were run in a clean Ubuntu 22.04 container, without the window. Not tested: Windows 10, and the RTX 4070 SUPER on Linux. Other graphics cards may work but have had less testing. More detail is in the [technical guide](docs/guide.md).

## Open source

Pathfinder is written in Rust and TypeScript with Tauri, and is licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. The packages also contain FFmpeg 9.1 with 29 fixes from the FFmpeg project that are not in a release yet, and LAME 4.1, both under the LGPL. Their source and build scripts are published with the release. See [third-party licenses](THIRD_PARTY_LICENSES.md).

[Build from source](docs/guide.md#build) · [Contribute](CONTRIBUTING.md) · [Roadmap](ROADMAP.md) · [Report a bug](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose)
