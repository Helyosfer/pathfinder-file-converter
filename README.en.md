# Pathfinder File Converter

[Türkçe](README.md) · **English**

**Convert files without uploading them.** Drop Word, Excel, PowerPoint, PDF, photo, video, audio and subtitle files into the window and click the format you want. The result is saved next to the original. Everything happens on your own computer: no account, no ads, and nothing about your use is sent anywhere.

[**Download Pathfinder 0.2.1**](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.1) · [Visual tour](docs/tour.md) · [Technical guide](docs/guide.md) · [Changelog](CHANGELOG.md)

![The Pathfinder window: images, video, audio, PDF and documents in folders of their own colour](docs/screenshots/window-en.png)

There are packages for Linux and for Windows 11 (preview). The interface is in English and Turkish.

## New in 0.2.1

- **Subtitles can be converted.** SRT, WebVTT and ASS files become each other or plain text. A text with times, such as a YouTube transcript or song lyrics, becomes subtitles.
- **Broken letters in old subtitles are repaired.** Turkish text that shows up as `þarký` or `ÅŸarkÄ±` becomes `şarkı` again.
- **TS videos can be opened.** Downloaded films, TV recordings and the videos of older cameras (`.ts`, `.mts`, `.m2ts`) become MP4. In most of them the picture is copied without compressing it again, so the work is quick and the picture keeps its quality.
- **Excel files follow the region of your computer.** Dates, numbers and currencies whose style is left to the computer are now written the way Windows writes them in 362 more regions, not only in Turkey and the United States.
- **What a camera wrote into the picture is removed as well.** Older cameras also store the recording date, the position and the model inside the picture stream; unless you choose to keep them, they no longer reach the result.

Version 0.2.0 brought PDFs from Office documents, e-books and the editing of PDF pages. The [changelog](CHANGELOG.md) lists everything.

## What converts to what?

| Your file | What you can turn it into |
|---|---|
| **Word**<br>`.docx` `.docm` `.dotx` `.dotm` | PDF, EPUB (e-book) |
| **Excel**<br>`.xlsx` `.xlsm` `.xltx` `.xltm` | PDF |
| **PowerPoint**<br>`.pptx` `.pptm` `.ppsx` `.ppsm` `.potx` `.potm` | PDF |
| **OpenDocument text**<br>`.odt` `.ott` `.fodt` | PDF, EPUB (e-book) |
| **OpenDocument spreadsheet**<br>`.ods` `.ots` `.fods` | PDF |
| **PDF**<br>`.pdf` | JPG, PNG, WebP (one picture per page)<br>A merged, reordered, split or smaller PDF |
| **Photos and images**<br>`.jpg` `.png` `.webp` `.heic` `.heif` `.avif` `.jxl` `.gif` `.tiff` `.bmp` | JPG, PNG, WebP, AVIF, GIF, TIFF, BMP, ICO, PDF |
| **Icons**<br>`.ico` | PNG, JPG, WebP, BMP, GIF |
| **Drawings**<br>`.svg` | PNG, JPG, WebP, ICO, PDF |
| **Video**<br>`.mp4` `.m4v` `.mov` `.mkv` `.webm` `.avi` `.ts` `.mts` `.m2ts` | MP4, MOV, MKV, WebM, AVI, GIF<br>Sound only: MP3, M4A, WAV, FLAC, OGG |
| **Audio**<br>`.mp3` `.m4a` `.aac` `.wav` `.flac` `.ogg` `.opus` | MP3, M4A, WAV, FLAC, OGG |
| **Subtitles**<br>`.srt` `.vtt` `.ass` `.ssa` | SRT, VTT (WebVTT), ASS, TXT (plain text) |
| **Text with times**<br>`.txt` | SRT, VTT (WebVTT), ASS |

In the app, every row offers the formats that type of file can be turned into. HEIC, JPEG XL, SVG and TS files can be opened, but not written. Small exceptions: HEIC cannot become ICO, and `.aac` counts as M4A, `.opus` as OGG, `.m4v` as MP4 and `.ssa` as ASS, so there is no conversion between them.

Good to know:

- Old Office files (`.doc`, `.xls`, `.ppt`) and password-protected documents cannot be opened.
- Macros in Office documents are never run.
- TIFF scans with several pages become one PDF or a folder of pictures, so no page is lost.
- A GIF made from a video shows at most the first 30 seconds of the video, and its longer side is at most 640 pixels.
- When MP4, MOV, MKV and TS files become MP4, MOV or MKV, a compatible video stream is copied as it is, without compressing it again, so it loses no quality. Sound that does not fit the new file becomes AAC, in stereo at most.
- If a TV recording holds several channels, the one with the largest picture is taken. Teletext, and subtitles that are stored as pictures, do not go into MP4. The result mentions both.
- The colours of HDR photos are adapted to ordinary screens. For HDR videos this happens when the video is compressed again; a video that is copied as it is stays HDR.
- Tags such as song title, artist and album cover are left out by default. To keep them, turn on **Keep location and device info** under **Settings → Advanced mode**. (M4A files never get the cover, and WAV files never carry tags.)
- In Excel files, dates, numbers and currencies whose style is left to the computer follow your computer's region: 3 April 2026 is 03/04/2026 in the United Kingdom and 4/3/2026 in the United States. Excel and ODS files that do not name a paper size come out on A4 or US Letter, also depending on the region.

## PDFs from Office documents

![PDFs that Pathfinder made from a sample Word, Excel and PowerPoint file](docs/screenshots/output-en.png)

The pages above are PDFs that Pathfinder made from sample files. Tables, charts, pictures, headers and footers, footnotes, text boxes and equations all make it into the PDF. The converter is part of Pathfinder; no other program runs behind it.

**It tells you what is missing.** Parts that could not be carried over, or had to change, are listed next to the file (shifted lines and pages are not):

![The document list. A note next to one file says that its comments are not in the PDF](docs/screenshots/documents-en.png)

**How close is it to Word?** We tried 637 public documents of 2 to 44 pages in which Word had recorded its own page count (we also used some of them during development):

| Number of pages | Documents |
|---|---|
| Same as in Word | 586 (92 percent) |
| One page more or fewer | 40 |
| Further off | 11 |

Calibri, Cambria, Arial, Times New Roman and Courier New are replaced with open fonts whose letters are exactly as wide. Other fonts are replaced with a similar one, and the result says so. Have a quick look at the PDF before you send an important document.

## E-books from Word files

![E-book settings: title, author, language, cover and the chapters it found](docs/screenshots/ebook-en.png)

The **EPUB** button turns a Word or ODT file into a book for phones, tablets and e-readers. The gear next to it opens the settings. There you can see the chapters that Pathfinder found, from headings or from lines like "Chapter 1", before you make the book.

## PDF pages

![The PDF pages window: a document with fourteen pages, two of them selected](docs/screenshots/pages-en.png)

**Pages** in a PDF row opens the document page by page. Drag pages to reorder them, and select pages to rotate or delete them. Add more PDFs and save everything as one file, extract the pages you selected, or save every page on its own. Bookmarks, links and form values are kept. The original PDF does not change.

## Smaller files

![The Compress menu: ready-made size limits and a custom limit in MB](docs/screenshots/size-en.png)

If an email or a form has a size limit, choose it under **Compress** or type your own. Pathfinder looks for the best quality that fits. This works for images, animated GIFs and scanned PDFs. In a scanned PDF only the page pictures shrink; text stays selectable. If the file cannot get that small, Pathfinder says so and leaves no new file behind. Videos cannot be compressed to a size yet.

## Subtitles

![The subtitle list: an old film subtitle has an SRT (UTF-8) button; the video transcript and the ASS file have become SRT](docs/screenshots/subtitles-en.png)

Turn SRT, WebVTT and ASS files into each other or into plain text. A `.txt` file with times (a YouTube transcript, or lyrics with times such as `[01:15]`) becomes subtitles too. Files saved in an old encoding get an extra button, such as **SRT (UTF-8)**: it writes the same subtitles again in UTF-8, which today's players understand. If an ASS file uses several styles or places text by hand, and that does not fit the new format, the result says so.

## Three looks

![The same window in three looks: Folders, Dial and Plain](docs/screenshots/looks-en.png)

Choose one under **Settings → Appearance**: **Folders** gives every type a folder in its own colour, **Dial** uses tinted glass cards, and **Plain** is mostly grey, with very little colour.

The [visual tour](docs/tour.md) shows everything step by step.

## Privacy and security

Online converters ask you to upload the file first. That is a poor fit for contracts, medical results, family photos or unreleased work. Pathfinder does the same job without sending your file anywhere.

| What Pathfinder does | How you can check it |
|---|---|
| **Converts on your computer.** No uploads, accounts, telemetry, crash reports or update checks. | The only network code is [`net.rs`](src-tauri/src/components/net.rs), described below. |
| **Keeps the video engine offline.** The bundled FFmpeg is built without network support. | In Pathfinder's folder (`/usr/lib/pathfinder` for the `.deb`), run `./pf-ffmpeg -protocols`: it lists only `file` and `pipe`. |
| **Leaves location and device details out.** Unless you choose to keep them in the settings, tags such as location, device, date and author are not copied from photos, videos and audio. The date and position that older cameras write into the picture itself are removed as well. The language of each audio and subtitle track is kept, and so are chapter titles. | Convert a photo and inspect the result with a tool such as ExifTool. |
| **Handles each file in a separate process.** A damaged file does not take the app down. The conversion process can use at most three quarters of the computer's memory (or 3 GB, if that is more); on Linux this limit does not cover videos that are encoded on the graphics card. | See [`worker.rs`](src-tauri/src/worker.rs). |
| **Protects your originals.** Existing files are never overwritten, and unfinished output is cleaned up. | See [`write.rs`](crates/pf-convert/src/write.rs). |

**The one download.** On Linux, some MP4, MOV and MKV conversions need Cisco's free OpenH264 component. Pathfinder asks first, downloads it once from Cisco (about 0.6 MB), and checks it against a built-in SHA-256 value. Your files are never part of that request. Windows uses the video encoder that comes with the system instead.

**What we do not claim:**

- Pathfinder has not had an independent security audit.
- Separate processes contain crashes, but they are not a full sandbox: they run with your user's file permissions.
- Removing tags is not anonymisation. Faces, voices and text inside the content stay as they are.
- The packages are not signed. `SHA256SUMS.txt` detects a damaged download, but does not prove who published it.
- On Windows, the interface uses Microsoft's WebView2 runtime. Microsoft updates it separately, under its own privacy terms, and the installer downloads it if it is missing.

Found a security problem? Please [report it privately](SECURITY.md).

## Install

Get the files from the [0.2.1 release](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.1).

| System | File | How |
|---|---|---|
| Windows 11 (preview) | `Pathfinder-0.2.1-windows-x64-setup.exe` | Run it; administrator rights are not needed |
| Windows 11, no installation (preview) | `Pathfinder-0.2.1-windows-x64-portable.zip` | Unpack it and run `Pathfinder.exe` |
| Most Linux desktops | `pathfinder-0.2.1-linux-x86_64.AppImage` | Make it executable, then open it |
| Ubuntu 22.04+, Debian 12+ | `pathfinder_0.2.1_amd64.deb` | `sudo apt install ./pathfinder_0.2.1_amd64.deb` |
| Linux, no installation | `pathfinder-0.2.1-linux-x86_64.tar.gz` | Unpack it and run `pathfinder` |

If you have an older version, install the new one over it; your settings stay. On Windows, the installer first opens the uninstaller of the old version: choose **Uninstall**, then **Close**. Pathfinder does not check for updates on its own; new versions appear on the [releases page](https://github.com/Helyosfer/pathfinder-file-converter/releases).

**Windows preview.** The packages are not signed, so Windows may say that it protected your PC or that the publisher is unknown. Continue only if you downloaded the file from this repository and its checksum matches. If Smart App Control is on in Windows 11, Pathfinder may not run at all. We do not recommend turning that protection off; wait for a signed version.

**Linux.** The packages use WebKitGTK 4.1 and GTK 3 from your system and need glibc 2.35 or newer. The `.deb` installs what is missing; for the AppImage and the archive, [see the guide](docs/guide.md#requirements).

To check a download, run this in the folder that contains it and `SHA256SUMS.txt`:

```sh
# Linux
sha256sum -c --ignore-missing SHA256SUMS.txt
```

```powershell
# Windows PowerShell: compare the value with the one in SHA256SUMS.txt
Get-FileHash .\Pathfinder-0.2.1-windows-x64-setup.exe
```

### Tested, and not tested

- **Windows 11 with an NVIDIA RTX 4070 SUPER:** The portable ZIP was tried, and all of the program's own tests passed there as well. With one of the last builds, two films of 2 GB each were converted to MP4 from start to end; picture and sound came out identical to the source. The installer was run over 0.2.0, and the settings stayed.
- **Linux:** The archive and the AppImage were tried on Ubuntu 26.04, on a virtual screen. In a clean Ubuntu 22.04 container, the `.deb` was installed over 0.2.0, used without its window, and removed. Encoding on the graphics card was tried with an AMD card.
- **TS recordings:** Of 266 real recordings that anyone can download (TV broadcasts, cameras, deliberately broken samples), 234 became MP4. The others lacked a picture or used a kind that cannot be decoded.
- **Arch Linux with an NVIDIA RTX 5060 Laptop GPU:** Only an early build of 0.2.0 was tried.
- **Not tested:** installing on a Windows computer that never had Pathfinder, Windows 10, Windows "N" editions, computers without WebView2, and AMD or Intel graphics cards on Windows. On Linux, Cisco's component was not tried again with this version. E-books made from Word files were checked with EPUBCheck, but not opened on a real phone or e-reader.

It may well work on other systems. If something goes wrong, [let us know](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose).

## Open source

Pathfinder is written in Rust and TypeScript with Tauri, and is licensed under [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. It lays out document pages with the open-source [Typst](https://github.com/typst/typst) engine. The packages also contain FFmpeg 9.1 (with 29 fixes from the FFmpeg project that are not in a release yet, and a small filter of our own that removes camera records) and LAME 4.1, both under the LGPL. Their source and build scripts are published with the release. See [third-party licenses](THIRD_PARTY_LICENSES.md).

[Build from source](docs/guide.md#build) · [Contribute](CONTRIBUTING.md) · [Roadmap](ROADMAP.md) · [Report a bug](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose)

<sub>The screenshots show the app's own interface in the dark theme, with made-up sample files. Pathfinder follows the light or dark theme of your computer.</sub>
