# Third-Party Licenses & Notices (Üçüncü Taraf Lisans Bildirimleri)

> Bu dosya `scripts/gen-licenses.py --write` ile gerçek Linux `x86_64` dağıtım
> grafiğinden otomatik üretilir ve `scripts/check.sh` içinde denetlenir (`scripts/gen-licenses.py --check`).
> İkili paketlerde her dağıtılan bileşenin özgün telif/lisans/NOTICE metinleri `licenses/`
> dizininde (`licenses/app/INDEX.md`, `licenses/ffmpeg/`, `licenses/lame/`, `licenses/openh264/`, `licenses/appimage/`,
> `licenses/inventory.json`) ve karşılık kaynak bilgileri `SOURCE-OFFER.txt` içinde sunulur.

Pathfinder kaynak kodu **MIT** (`LICENSE-MIT`) veya **Apache-2.0** (`LICENSE-APACHE`)
altında çift lisanslıdır. Ana `pathfinder` ikilisinde statik bağlı GPL/AGPL veya salt-LGPL
bağımlılık bulunmaz.

## Dağıtım Sınıfları Özeti (`x86_64-unknown-linux-gnu`)

| Sınıf | Sayı | Dağıtılan Paketler | Açıklama |
|---|---:|---|---|
| 1. Ana uygulamaya statik bağlanan Rust/yerel kod | 615 | `.tar.gz`, `AppImage`, `.deb` | `cargo tree --target x86_64-unknown-linux-gnu -e normal` (proc-macro hariç) |
| 2. Tauri arayüzüne gömülen JS/CSS/fontlar | 10 | `.tar.gz`, `AppImage`, `.deb` | React, React DOM, IBM Plex Sans (OFL-1.1), i18next, Tauri API |
| 3. Ayrı yan ikili `pf-ffmpeg` bileşenleri | 11 | `.tar.gz`, `AppImage`, `.deb` | FFmpeg 9.1 (LGPL-2.1+), henüz sürüme girmemiş 29 upstream düzeltmesi ve 1 kendi ekimizle (`scripts/ffmpeg/patches`) + statik kodlayıcı/çözücüler |
| 4. Ayrı yüklenen `libmp3lame.so.0` | 1 | `.tar.gz`, `AppImage`, `.deb` | Yamasız LAME 4.1 (LGPL-2.0+), `dlopen` ile dinamik yüklenir |
| 5. AppImage çalışma zamanı ve statik kütüphaneleri | 7 | Yalnızca `AppImage` | `type2-runtime` 20251108 + musl, libfuse 3.15.0 (LGPL-2.1), squashfuse, zstd, zlib, mimalloc |
| 6. Yalnızca derleme/test/diğer hedef araçları | 407 | Dağıtılmaz | proc-macro, build/dev crate'ler, npm devDependencies (`lightningcss` vb.), `meson`/`ninja` |
| 7. Sistem kütüphaneleri | 7 | Dağıtılmaz (OS sağlar) | `glibc >= 2.35`, `libwebkit2gtk-4.1`, `libgtk-3`, `libsoup-3.0`, `libdbus-1` vb. |

## 1. Ayrı Yan İkili, Paylaşımlı Kütüphane ve AppImage Çalışma Zamanı

### A. LAME Paylaşımlı Kütüphanesi (`libmp3lame.so.0`)

- **LAME 4.1** — **LGPL-2.0-or-later** (`SHA-256: 9e429838b6f7d222c1c8b13aba22adf51a3dbb5e85ef835a1a9dc3d17967bb11`)
- Üst kaynak: https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz
- Ana `pathfinder` ikilisine statik bağlanmaz; çalışma zamanında `dlopen` ile yüklenir ve kullanıcı tarafından uyumlu bir derlemeyle değiştirilebilir.
- Özgün metin: `licenses/lame/lame-4.1-COPYING`; karşılık kaynak arşivi: `pathfinder-0.2.1-corresponding-source.tar.gz`.

### B. `pf-ffmpeg` Yan İkilisi (`scripts/build-ffmpeg.sh`)

`pf-ffmpeg`, ana sürece bağlanmayan ayrı bir yürütülebilir yan ikilidir (`--disable-gpl`, `--disable-nonfree`, `--disable-version3`, `--disable-network`, yalnızca `file`/`pipe`). Özgün lisans metinleri ve `buildconf.txt` her pakette `licenses/ffmpeg/` altında, tam karşılık kaynaklar `pathfinder-0.2.1-corresponding-source.tar.gz` içinde sunulur.

| Bileşen | Sürüm | Lisans | Üst Kaynak | Arşiv SHA-256 |
|---|---|---|---|---|
| `ffmpeg` | `9.1` | LGPL-2.1-or-later | https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz | `1a4d394ae63d190a…` |
| `openh264` | `2.7.0` | BSD-2-Clause (yalnızca C API başlıkları / headers only) | https://github.com/cisco/openh264/archive/refs/tags/v2.7.0.tar.gz | `5178775c8b440073…` |
| `libvpx` | `1.17.0` | BSD-3-Clause + PATENTS | https://github.com/webmproject/libvpx/archive/refs/tags/v1.17.0.tar.gz | `1020f184046187ba…` |
| `opus` | `1.6.1` | BSD-3-Clause | https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz | `6ffcb593207be925…` |
| `dav1d` | `1.5.5` | BSD-2-Clause | https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz | `ca96b1d0ba3f01f5…` |
| `lame` | `4.1` | LGPL-2.0-or-later | https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz | `9e429838b6f7d222…` |
| `zlib` | `1.4` | Zlib | https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.xz | `4f11c512053d7bab…` |
| `libdrm` | `2.4.134` | MIT | https://dri.freedesktop.org/libdrm/libdrm-2.4.134.tar.xz | `ac5e74d157830eb8…` |
| `libva` | `2.24.1` | MIT | https://github.com/intel/libva/releases/download/2.24.1/libva-2.24.1.tar.bz2 | `eec6050b52876f22…` |
| `vkheaders` | `1.4.357.0` | Apache-2.0 OR MIT | https://github.com/KhronosGroup/Vulkan-Headers/archive/refs/tags/vulkan-sdk-1.4.357.0.tar.gz | `e87dce08116151f6…` |
| `nvheaders` | `12.1.14.0` | MIT | https://github.com/FFmpeg/nv-codec-headers/archive/refs/tags/n12.1.14.0.tar.gz | `2fefaa227d2a3b41…` |

> **OpenH264:** `pf-ffmpeg` Cisco'nun OpenH264 kodunu içermez. OpenH264 2.7.0 kaynak arşivinden yalnızca C API başlıkları (BSD-2-Clause, `licenses/ffmpeg/openh264-2.7.0-LICENSE`) Pathfinder'ın kendi ara katmanına (`scripts/ffmpeg/openh264-shim/pf_openh264.c`, MIT OR Apache-2.0) derlenir. / *`pf-ffmpeg` contains no OpenH264 code; only the BSD-2-Clause C API headers are compiled into Pathfinder's own loader.*

### B2. İsteğe Bağlı Bileşen: Cisco OpenH264 İkilisi (Dağıtılmaz / Not Distributed)

- Cisco'nun resmi ikilisi (`2.7.0`) hiçbir Pathfinder paketinde yoktur. Kullanıcı isterse uygulama onu Ayarlar'dan, doğrudan Cisco'dan indirir: https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2 (`.bz2` SHA-256 `44ad0dd2c5af2bac…`, `.so` SHA-256 `1522f873a482923c…`).
- İndirilen ikiliye Cisco'nun lisansı uygulanır: https://www.openh264.org/BINARY_LICENSE.txt (tam metin: `licenses/openh264/openh264-BINARY_LICENSE.txt` ve uygulama içinde). *Cisco's binary is not distributed with Pathfinder; when you download it, Cisco's BINARY_LICENSE applies.*
- **Patent notu / Patent note:** Cisco'nun AVC/H.264 patent lisansı yalnızca Cisco'nun kendi dağıttığı ikiliyi kapsar (`https://www.openh264.org/faq.html`). FFmpeg'in yerleşik çözücüleri (H.264, HEVC dahil), donanım kodlayıcıları (NVENC, VAAPI, Vulkan) ve AAC bu kapsamın dışındadır. Pathfinder ücretsiz, ticari olmayan bir açık kaynak projedir; bir hak sahibi itiraz ederse ilgili biçim ya da bileşen kaldırılır. *Cisco's patent license covers only Cisco's own binary. FFmpeg's built-in decoders, hardware encoders and AAC are outside it. Pathfinder is a free, non-commercial open-source project; if a rights holder objects, the affected format or component will be removed.*

### C. AppImage Çalışma Zamanı (Yalnızca `.AppImage` — `type2-runtime` 20251108)

- İkili SHA-256: `2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d` | Kaynak arşivi SHA-256: `4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95`
- Özgün tam lisans metni (`Copyright (c) 2004-23 probonopd` ve üçüncü taraf listesi dahil) ile tüm statik kütüphane bildirimleri `licenses/appimage/` altında, `type2-runtime` + `libfuse 3.15.0` + `squashfuse 0.5.2` karşılık kaynakları ve yeniden bağlama adımları `pathfinder-0.2.1-corresponding-source.tar.gz` içinde sunulur.

| Bileşen | Sürüm | Lisans | Özgün Bildirim Dosyası (`licenses/appimage/`) |
|---|---|---|---|
| `type2-runtime` | `20251108` | MIT | `type2-runtime-20251108-LICENSE.txt` |
| `libfuse` | `3.15.0` | LGPL-2.1-only | `libfuse-3.15.0-LGPL2.txt` |
| `squashfuse` | `0.5.2` | BSD-2-Clause | `squashfuse-0.5.2-LICENSE.txt` |
| `musl` | `1.2.5` | MIT | `musl-1.2.5-COPYRIGHT.txt` |
| `zstd` | `1.5.x/1.6.0 (Alpine 3.21 zstd-static)` | BSD-3-Clause OR GPL-2.0-only | `zstd-LICENSE.txt` |
| `zlib` | `1.4 (Alpine 3.21 zlib-static)` | Zlib | `zlib-1.4-LICENSE.txt` |
| `mimalloc` | `2.1.x (Alpine 3.21 mimalloc-dev)` | MIT | `mimalloc-LICENSE.txt` |

## 2. Özel Bildirim ve Kaynak Erişimi Gerektiren Lisanslar

### A. Gömülü Ön Yüz ve Yazı Tipleri (`licenses/app/frontend/`)

| Paket | Sürüm | Lisans | Not |
|---|---|---|---|
| `@fontsource/ibm-plex-sans` | `5.3.1` | OFL-1.1 | IBM Corp. telifi + tam SIL OFL 1.1 metni |
| `@tauri-apps/api` | `2.13.0` | MIT | Özgün paket LICENSE/NOTICE metni |
| `@tauri-apps/plugin-dialog` | `2.9.0` | MIT | Özgün paket LICENSE/NOTICE metni |
| `@tauri-apps/plugin-opener` | `2.7.3` | MIT | Özgün paket LICENSE/NOTICE metni |
| `html-parse-stringify` | `4.0.1` | MIT | Özgün paket LICENSE/NOTICE metni |
| `i18next` | `27.2.15` | MIT | Özgün paket LICENSE/NOTICE metni |
| `react` | `19.3.1` | MIT | Meta Platforms, Inc. telifi + tam MIT metni |
| `react-dom` | `19.3.1` | MIT | Meta Platforms, Inc. telifi + tam MIT metni |
| `react-i18next` | `18.0.4` | MIT | Özgün paket LICENSE/NOTICE metni |
| `scheduler` | `0.28.0` | MIT | Meta Platforms, Inc. telifi + tam MIT metni |

Word, Excel, PowerPoint ve OpenDocument belgeleri için ana programa gömülen yazı tipleri (`crates/pf-office/fonts`; tam metinler `licenses/app/fonts/`):

| Yazı tipi | Sürüm | Lisans | Dosya | Not |
|---|---|---|---:|---|
| Caladea | `1.002` | Apache-2.0 | 4 | Değiştirilmedi |
| Carlito | `1.103` | OFL-1.1 | 4 | Değiştirilmedi |
| DejaVu Sans | `2.37` | Bitstream-Vera | 4 | Değiştirilmedi |
| Liberation Fonts | `2.1.5` | OFL-1.1 | 12 | Değiştirilmedi |
| Pathfinder Narrow Sans | `1.0` | OFL-1.1 | 4 | Liberation Sans 2.1.5'ten daraltılmış, adı değiştirilmiş sürüm (`scripts/fonts/make-narrow.py`) |
| STIX Two Math | `2.12` | OFL-1.1 | 1 | Değiştirilmedi |

Aynı motora gömülen, başka projelerden alınmış veri tabloları (`crates/pf-office`; özgün NOTICE ve lisans metinleri `licenses/app/data/`):

| Kaynak | Sürüm | Lisans | Tablolar | Alınan |
|---|---|---|---|---|
| [docx4j](https://github.com/plutext/docx4j/tree/docx4j-17.3.0) | `17.3.0` | Apache-2.0 | `fonts/satir-olculeri.txt`, `src/lookalikes.txt`, `src/drawing/warps.txt` | Yazı tiplerinin satır ölçüleri (`word-line-metrics.properties`; `lookalikes.txt`te bir bölümü) ve ECMA-376'nın eğri yazı tanımları (`presetTextWarpDefinitions.xml`), başka biçimde yazılmış |
| [apache-poi](https://github.com/apache/poi/tree/REL_5_5_1) | `5.5.1` | Apache-2.0 | `src/drawing/presets.txt` | ECMA-376'nın hazır şekil tanımları (`presetShapeDefinitions.xml`), başka biçimde yazılmış |

### B. Dağıtılan Linux Çalışma Zamanı MPL-2.0 Bileşenleri (MPL-2.0 §3.2)

Linux `x86_64` `pathfinder` ikilisine statik bağlanan **21** MPL-2.0 Rust paketi aşağıdadır. Pathfinder bu paketlerin hiçbirinde kaynak dosyası değişikliği yapmaz (`modifications: none`); her paketin tam kaynak arşivi aşağıdaki sabitlenmiş crates.io adreslerinden ve `pathfinder-0.2.1-corresponding-source.tar.gz` içindeki `mpl-crates/` dizininden erişilebilir.
*(Not: `1` derleme-zamanı proc-macro crate'i [`cssparser-macros`] ve `12` yalnızca geliştirme/derleme aracı npm paketi [`lightningcss*`] son ikiliye gömülmez.)*

| Crate | Sürüm | Değişiklik | Kaynak Arşivi (crates.io) |
|---|---|---|---|
| `avif-parse` | `2.1.0` | Yok | https://static.crates.io/crates/avif-parse/avif-parse-2.1.0.crate |
| `cssparser` | `0.38.0` | Yok | https://static.crates.io/crates/cssparser/cssparser-0.38.0.crate |
| `dtoa-short` | `0.3.5` | Yok | https://static.crates.io/crates/dtoa-short/dtoa-short-0.3.5.crate |
| `option-ext` | `0.2.0` | Yok | https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate |
| `selectors` | `0.41.0` | Yok | https://static.crates.io/crates/selectors/selectors-0.41.0.crate |
| `symphonia` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia/symphonia-0.6.1.crate |
| `symphonia-bundle-flac` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-bundle-flac/symphonia-bundle-flac-0.6.1.crate |
| `symphonia-bundle-mp3` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-bundle-mp3/symphonia-bundle-mp3-0.6.1.crate |
| `symphonia-codec-aac` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-codec-aac/symphonia-codec-aac-0.6.1.crate |
| `symphonia-codec-adpcm` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-codec-adpcm/symphonia-codec-adpcm-0.6.1.crate |
| `symphonia-codec-alac` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-codec-alac/symphonia-codec-alac-0.6.1.crate |
| `symphonia-codec-pcm` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-codec-pcm/symphonia-codec-pcm-0.6.1.crate |
| `symphonia-codec-vorbis` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-codec-vorbis/symphonia-codec-vorbis-0.6.1.crate |
| `symphonia-common` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-common/symphonia-common-0.6.1.crate |
| `symphonia-core` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-core/symphonia-core-0.6.1.crate |
| `symphonia-format-caf` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-format-caf/symphonia-format-caf-0.6.1.crate |
| `symphonia-format-isomp4` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-format-isomp4/symphonia-format-isomp4-0.6.1.crate |
| `symphonia-format-mkv` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-format-mkv/symphonia-format-mkv-0.6.1.crate |
| `symphonia-format-ogg` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-format-ogg/symphonia-format-ogg-0.6.1.crate |
| `symphonia-format-riff` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-format-riff/symphonia-format-riff-0.6.1.crate |
| `symphonia-metadata` | `0.6.1` | Yok | https://static.crates.io/crates/symphonia-metadata/symphonia-metadata-0.6.1.crate |

### C. Diğer Özel Bildirimler

- **SIL Open Font License 1.1** (`https://openfontlicense.org/`): `@fontsource/ibm-plex-sans` (5.3.1) — IBM Corp. telif bildirimi ve tam OFL 1.1 metni `licenses/app/frontend/` içinde sunulur. Carlito, Liberation, Pathfinder Narrow Sans ve STIX Two Math metinleri `licenses/app/fonts/` içindedir.
- **Independent JPEG Group (IJG):** `mozjpeg` (0.10.13), `mozjpeg-sys` (2.2.3) — *"This software is based in part on the work of the Independent JPEG Group."*
- **Unicode-3.0** (`https://www.unicode.org/license.txt`): `icu_*`, `unicode-normalization`, `yoke`, `zerovec` vb. (özgün metinler `licenses/app/notices/` içinde).

## 3. Ana Uygulamaya Statik Bağlanan Rust Bağımlılıkları (`x86_64-unknown-linux-gnu`, 615 paket)

| Paket | Sürüm | SPDX İfadesi | Seçilen Lisans |
|---|---|---|---|
| `ab_glyph_rasterizer` | `0.1.10` | Apache-2.0 | Apache-2.0 |
| `adler2` | `2.0.1` | 0BSD OR MIT OR Apache-2.0 | MIT |
| `aes` | `0.9.4` | MIT OR Apache-2.0 | MIT |
| `aho-corasick` | `1.1.5` | Unlicense OR MIT | MIT |
| `aligned` | `0.4.3` | MIT OR Apache-2.0 | MIT |
| `aligned-vec` | `0.6.4` | MIT | MIT |
| `alloc-no-stdlib` | `2.0.4` | BSD-3-Clause | BSD-3-Clause |
| `alloc-no-stdlib` | `3.0.0` | BSD-3-Clause | BSD-3-Clause |
| `alloc-stdlib` | `0.2.4` | BSD-3-Clause | BSD-3-Clause |
| `alloc-stdlib` | `0.3.0` | BSD-3-Clause | BSD-3-Clause |
| `anyhow` | `1.0.105` | MIT OR Apache-2.0 | MIT |
| `aotuv_lancer_vorbis_sys` | `0.1.6` | BSD-3-Clause | BSD-3-Clause |
| `approx` | `0.5.1` | Apache-2.0 | Apache-2.0 |
| `archmage` | `0.9.33` | MIT OR Apache-2.0 | MIT |
| `arrayref` | `0.3.9` | BSD-2-Clause | BSD-2-Clause |
| `arrayvec` | `0.7.9` | MIT OR Apache-2.0 | MIT |
| `as-slice` | `0.2.1` | MIT OR Apache-2.0 | MIT |
| `assert_matches` | `1.5.0` | MIT/Apache-2.0 | MIT |
| `async-broadcast` | `0.7.2` | MIT OR Apache-2.0 | MIT |
| `async-channel` | `2.5.0` | Apache-2.0 OR MIT | MIT |
| `async-executor` | `1.14.1` | Apache-2.0 OR MIT | MIT |
| `async-io` | `2.7.0` | Apache-2.0 OR MIT | MIT |
| `async-lock` | `3.5.0` | Apache-2.0 OR MIT | MIT |
| `async-process` | `2.6.0` | Apache-2.0 OR MIT | MIT |
| `async-signal` | `0.2.15` | Apache-2.0 OR MIT | MIT |
| `async-task` | `4.8.0` | Apache-2.0 OR MIT | MIT |
| `atk` | `0.19.0` | MIT | MIT |
| `atk-sys` | `0.19.0` | MIT | MIT |
| `atomic-waker` | `1.1.2` | Apache-2.0 OR MIT | MIT |
| `atomig` | `0.4.3` | MIT/Apache-2.0 | MIT |
| `av-scenechange` | `0.14.1` | MIT | MIT |
| `av1-grain` | `0.2.5` | BSD-2-Clause | BSD-2-Clause |
| `avif-decode` | `3.0.0` | BSD-3-Clause | BSD-3-Clause |
| `avif-parse` | `2.1.0` | MPL-2.0 | MPL-2.0 |
| `avif-serialize` | `0.8.9` | BSD-3-Clause | BSD-3-Clause |
| `az` | `1.3.0` | MIT/Apache-2.0 | MIT |
| `base64` | `0.22.1` | MIT OR Apache-2.0 | MIT |
| `base64` | `0.23.1` | MIT OR Apache-2.0 | MIT |
| `biblatex` | `0.12.0` | MIT OR Apache-2.0 | MIT |
| `bincode` | `1.3.3` | MIT | MIT |
| `bit-set` | `0.11.1` | Apache-2.0 OR MIT | MIT |
| `bit-set` | `0.8.0` | Apache-2.0 OR MIT | MIT |
| `bit-vec` | `0.10.2` | Apache-2.0 OR MIT | MIT |
| `bit-vec` | `0.8.0` | Apache-2.0 OR MIT | MIT |
| `bitflags` | `1.3.2` | MIT/Apache-2.0 | MIT |
| `bitflags` | `2.13.2` | MIT OR Apache-2.0 | MIT |
| `bitreader` | `0.3.11` | MIT OR Apache-2.0 | MIT |
| `bitstream-io` | `4.10.0` | MIT/Apache-2.0 | MIT |
| `bitvec` | `1.1.1` | MIT | MIT |
| `block-buffer` | `0.12.3` | MIT OR Apache-2.0 | MIT |
| `block-padding` | `0.4.2` | MIT OR Apache-2.0 | MIT |
| `blocking` | `1.7.0` | Apache-2.0 OR MIT | MIT |
| `brotli` | `8.0.4` | BSD-3-Clause AND MIT | BSD-3-Clause AND MIT |
| `brotli` | `9.1.6` | BSD-3-Clause AND MIT | BSD-3-Clause AND MIT |
| `brotli-decompressor` | `5.0.3` | BSD-3-Clause/MIT | MIT |
| `brotli-decompressor` | `6.4.2` | BSD-3-Clause/MIT | MIT |
| `bumpalo` | `3.20.4` | MIT OR Apache-2.0 | MIT |
| `by_address` | `1.2.1` | MIT OR Apache-2.0 | MIT |
| `bytemuck` | `1.25.2` | Zlib OR Apache-2.0 OR MIT | MIT |
| `byteorder` | `1.5.1` | Unlicense OR MIT | MIT |
| `byteorder-lite` | `0.1.0` | Unlicense OR MIT | MIT |
| `bytes` | `1.12.2` | MIT | MIT |
| `bzip2` | `0.6.1` | MIT OR Apache-2.0 | MIT |
| `cairo-rs` | `0.22.11` | MIT | MIT |
| `cairo-sys-rs` | `0.22.9` | MIT | MIT |
| `camino` | `1.2.6` | MIT OR Apache-2.0 | MIT |
| `cargo-platform` | `0.3.3` | MIT OR Apache-2.0 | MIT |
| `cargo_metadata` | `0.23.1` | MIT | MIT |
| `cbc` | `0.2.1` | MIT OR Apache-2.0 | MIT |
| `cfb` | `0.14.0` | MIT | MIT |
| `cfb` | `0.7.3` | MIT | MIT |
| `cfg-if` | `1.0.5` | MIT OR Apache-2.0 | MIT |
| `chardetng` | `1.0.0` | Apache-2.0 OR MIT | MIT |
| `chinese-number` | `0.7.8` | MIT | MIT |
| `chinese-variant` | `1.1.6` | MIT | MIT |
| `ciborium` | `0.2.2` | Apache-2.0 | Apache-2.0 |
| `ciborium-io` | `0.2.2` | Apache-2.0 | Apache-2.0 |
| `ciborium-ll` | `0.2.2` | Apache-2.0 | Apache-2.0 |
| `cipher` | `0.5.2` | MIT OR Apache-2.0 | MIT |
| `citationberg` | `0.7.0` | MIT OR Apache-2.0 | MIT |
| `cobs` | `0.3.0` | MIT OR Apache-2.0 | MIT |
| `codex` | `0.3.0` | Apache-2.0 | Apache-2.0 |
| `color` | `0.3.3` | Apache-2.0 OR MIT | MIT |
| `color_quant` | `1.1.0` | MIT | MIT |
| `comemo` | `0.5.1` | MIT OR Apache-2.0 | MIT |
| `concurrent-queue` | `2.5.0` | Apache-2.0 OR MIT | MIT |
| `const-oid` | `0.10.3` | Apache-2.0 OR MIT | MIT |
| `constant_time_eq` | `0.6.2` | CC0-1.0 OR MIT-0 OR Apache-2.0 | Apache-2.0 |
| `cookie` | `0.18.4` | MIT OR Apache-2.0 | MIT |
| `core_detect` | `1.0.0` | MIT/Apache-2.0 | MIT |
| `core_maths` | `0.1.1` | MIT | MIT |
| `cpubits` | `0.1.1` | MIT OR Apache-2.0 | MIT |
| `cpufeatures` | `0.3.2` | MIT OR Apache-2.0 | MIT |
| `crc32fast` | `1.5.6` | MIT OR Apache-2.0 | MIT |
| `crossbeam-channel` | `0.5.17` | MIT OR Apache-2.0 | MIT |
| `crossbeam-deque` | `0.8.8` | MIT OR Apache-2.0 | MIT |
| `crossbeam-epoch` | `0.9.21` | MIT OR Apache-2.0 | MIT |
| `crossbeam-utils` | `0.8.23` | MIT OR Apache-2.0 | MIT |
| `crypto-common` | `0.2.2` | MIT OR Apache-2.0 | MIT |
| `cssparser` | `0.38.0` | MPL-2.0 | MPL-2.0 |
| `csv` | `1.4.0` | Unlicense/MIT | MIT |
| `csv-core` | `0.1.13` | Unlicense/MIT | MIT |
| `ctor` | `1.0.15` | Apache-2.0 OR MIT | MIT |
| `darling` | `0.24.1` | MIT | MIT |
| `darling_core` | `0.24.1` | MIT | MIT |
| `data-url` | `0.3.2` | MIT OR Apache-2.0 | MIT |
| `dbus` | `0.9.12` | Apache-2.0/MIT | MIT |
| `deranged` | `0.5.9` | MIT OR Apache-2.0 | MIT |
| `derive_more` | `2.1.1` | MIT | MIT |
| `digest` | `0.11.3` | MIT OR Apache-2.0 | MIT |
| `dirs` | `7.0.0` | MIT OR Apache-2.0 | MIT |
| `dirs-sys` | `0.5.0` | MIT OR Apache-2.0 | MIT |
| `dlopen2` | `0.8.2` | MIT | MIT |
| `dom_query` | `0.30.0` | MIT | MIT |
| `dpi` | `0.1.2` | Apache-2.0 AND MIT | Apache-2.0 AND MIT |
| `dtoa` | `1.0.11` | MIT OR Apache-2.0 | MIT |
| `dtoa-short` | `0.3.5` | MPL-2.0 | MPL-2.0 |
| `dunce` | `1.0.5` | CC0-1.0 OR MIT-0 OR Apache-2.0 | Apache-2.0 |
| `dyn-clone` | `1.0.20` | MIT OR Apache-2.0 | MIT |
| `ecb` | `0.2.1` | MIT OR Apache-2.0 | MIT |
| `ecow` | `0.2.6` | MIT OR Apache-2.0 | MIT |
| `either` | `1.19.0` | MIT OR Apache-2.0 | MIT |
| `encoding_rs` | `0.8.44` | (Apache-2.0 OR MIT) AND BSD-3-Clause | BSD-3-Clause AND MIT |
| `endi` | `1.1.1` | MIT | MIT |
| `enough` | `0.4.5` | MIT OR Apache-2.0 | MIT |
| `enum-ordinalize` | `4.4.2` | MIT | MIT |
| `enumflags2` | `0.7.12` | MIT OR Apache-2.0 | MIT |
| `equator` | `0.4.2` | MIT | MIT |
| `equivalent` | `1.0.3` | Apache-2.0 OR MIT | MIT |
| `erased-serde` | `0.4.12` | MIT OR Apache-2.0 | MIT |
| `errno` | `0.3.15` | MIT OR Apache-2.0 | MIT |
| `euclid` | `0.22.14` | MIT OR Apache-2.0 | MIT |
| `event-listener` | `5.4.2` | Apache-2.0 OR MIT | MIT |
| `event-listener-strategy` | `0.5.4` | Apache-2.0 OR MIT | MIT |
| `exoquant` | `0.2.0` | MIT | MIT |
| `extended` | `0.1.0` | MIT | MIT |
| `fallible_collections` | `0.5.2` | MIT OR Apache-2.0 | MIT |
| `fancy-regex` | `0.16.2` | MIT | MIT |
| `fast-ssim2` | `0.10.1` | BSD-2-Clause AND BSD-3-Clause AND MIT | BSD-2-Clause AND BSD-3-Clause AND MIT |
| `fastrand` | `2.5.0` | Apache-2.0 OR MIT | MIT |
| `fax` | `0.2.7` | MIT | MIT |
| `fdeflate` | `0.3.7` | MIT OR Apache-2.0 | MIT |
| `fearless_simd` | `0.4.1` | Apache-2.0 OR MIT | MIT |
| `fearless_simd` | `1.3.0` | Apache-2.0 OR MIT | MIT |
| `field-offset` | `0.3.7` | MIT OR Apache-2.0 | MIT |
| `flate2` | `1.1.11` | MIT OR Apache-2.0 | MIT |
| `float-cmp` | `0.9.0` | MIT | MIT |
| `fnv` | `1.0.7` | Apache-2.0 / MIT | MIT |
| `foldhash` | `0.2.0` | Zlib | Zlib |
| `font-types` | `0.11.3` | MIT OR Apache-2.0 | MIT |
| `font-types` | `0.12.7` | MIT OR Apache-2.0 | MIT |
| `fontconfig-parser` | `0.5.9` | MIT | MIT |
| `fontdb` | `0.23.0` | MIT | MIT |
| `form_urlencoded` | `1.2.3` | MIT OR Apache-2.0 | MIT |
| `funty` | `2.0.0` | MIT | MIT |
| `futures-channel` | `0.3.34` | MIT OR Apache-2.0 | MIT |
| `futures-core` | `0.3.34` | MIT OR Apache-2.0 | MIT |
| `futures-executor` | `0.3.34` | MIT OR Apache-2.0 | MIT |
| `futures-io` | `0.3.34` | MIT OR Apache-2.0 | MIT |
| `futures-lite` | `2.7.0` | Apache-2.0 OR MIT | MIT |
| `futures-task` | `0.3.34` | MIT OR Apache-2.0 | MIT |
| `futures-util` | `0.3.34` | MIT OR Apache-2.0 | MIT |
| `gdk` | `0.19.0` | MIT | MIT |
| `gdk-pixbuf` | `0.22.11` | MIT | MIT |
| `gdk-pixbuf-sys` | `0.22.9` | MIT | MIT |
| `gdk-sys` | `0.19.0` | MIT | MIT |
| `gdkwayland-sys` | `0.19.0` | MIT | MIT |
| `gdkx11` | `0.19.0` | MIT | MIT |
| `gdkx11-sys` | `0.19.0` | MIT | MIT |
| `getrandom` | `0.2.17` | MIT OR Apache-2.0 | MIT |
| `getrandom` | `0.3.4` | MIT OR Apache-2.0 | MIT |
| `getrandom` | `0.4.4` | MIT OR Apache-2.0 | MIT |
| `gif` | `0.13.3` | MIT OR Apache-2.0 | MIT |
| `gif` | `0.14.2` | MIT OR Apache-2.0 | MIT |
| `gio` | `0.22.11` | MIT | MIT |
| `gio-sys` | `0.22.11` | MIT | MIT |
| `glib` | `0.22.11` | MIT | MIT |
| `glib-sys` | `0.22.11` | MIT | MIT |
| `glidesort` | `0.1.2` | MIT OR Apache-2.0 | MIT |
| `glob` | `0.3.4` | MIT OR Apache-2.0 | MIT |
| `gobject-sys` | `0.22.9` | MIT | MIT |
| `gtk` | `0.19.0` | MIT | MIT |
| `gtk-sys` | `0.19.0` | MIT | MIT |
| `guillotiere` | `0.7.0` | MIT/Apache-2.0 | MIT |
| `half` | `2.7.1` | MIT OR Apache-2.0 | MIT |
| `hashbrown` | `0.12.3` | MIT OR Apache-2.0 | MIT |
| `hashbrown` | `0.17.2` | MIT OR Apache-2.0 | MIT |
| `hayagriva` | `0.10.1` | MIT OR Apache-2.0 | MIT |
| `hayro` | `0.10.0` | Apache-2.0 OR MIT | MIT |
| `hayro` | `0.7.1` | Apache-2.0 OR MIT | MIT |
| `hayro-ccitt` | `0.3.0` | Apache-2.0 OR MIT | MIT |
| `hayro-ccitt` | `0.4.0` | Apache-2.0 OR MIT | MIT |
| `hayro-ccitt` | `0.6.0` | Apache-2.0 OR MIT | MIT |
| `hayro-cmap` | `0.1.2` | Apache-2.0 OR MIT | MIT |
| `hayro-font` | `0.6.0` | Apache-2.0 OR MIT | MIT |
| `hayro-interpret` | `0.10.0` | Apache-2.0 OR MIT | MIT |
| `hayro-interpret` | `0.7.0` | Apache-2.0 OR MIT | MIT |
| `hayro-jbig2` | `0.3.1` | Apache-2.0 OR MIT | MIT |
| `hayro-jbig2` | `0.5.0` | Apache-2.0 OR MIT | MIT |
| `hayro-jpeg2000` | `0.3.5` | Apache-2.0 OR MIT | MIT |
| `hayro-jpeg2000` | `0.6.0` | Apache-2.0 OR MIT | MIT |
| `hayro-postscript` | `0.2.0` | Apache-2.0 OR MIT | MIT |
| `hayro-svg` | `0.7.0` | Apache-2.0 OR MIT | MIT |
| `hayro-syntax` | `0.10.0` | Apache-2.0 OR MIT | MIT |
| `hayro-syntax` | `0.7.2` | Apache-2.0 OR MIT | MIT |
| `hayro-write` | `0.7.0` | Apache-2.0 OR MIT | MIT |
| `heck` | `0.5.0` | MIT OR Apache-2.0 | MIT |
| `heifer-hevc-dec` | `1.7.0` | MIT OR Apache-2.0 | MIT |
| `hex` | `0.4.3` | MIT OR Apache-2.0 | MIT |
| `how-far` | `0.1.0` | MIT OR Apache-2.0 | MIT |
| `html5ever` | `0.40.1` | MIT OR Apache-2.0 | MIT |
| `http` | `1.6.0` | MIT OR Apache-2.0 | MIT |
| `httparse` | `1.10.1` | MIT OR Apache-2.0 | MIT |
| `hybrid-array` | `0.4.16` | MIT OR Apache-2.0 | MIT |
| `hypher` | `0.1.8` | MIT OR Apache-2.0 | MIT |
| `ico` | `0.6.0` | MIT | MIT |
| `icu_collator` | `2.4.1` | Unicode-3.0 | Unicode-3.0 |
| `icu_collator_data` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_collections` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_locale` | `2.4.1` | Unicode-3.0 | Unicode-3.0 |
| `icu_locale_core` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_locale_data` | `2.4.1` | Unicode-3.0 | Unicode-3.0 |
| `icu_locale_fallback` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_locale_fallback_data` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_normalizer` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_normalizer_data` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_properties` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_properties_data` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_provider` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_provider_blob` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_segmenter` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `icu_segmenter_data` | `2.4.0` | Unicode-3.0 | Unicode-3.0 |
| `id3` | `1.17.6` | MIT | MIT |
| `ident_case` | `1.0.1` | MIT/Apache-2.0 | MIT |
| `idna` | `1.1.0` | MIT OR Apache-2.0 | MIT |
| `idna_adapter` | `1.2.2` | Apache-2.0 OR MIT | MIT |
| `image` | `0.25.10` | MIT OR Apache-2.0 | MIT |
| `image-webp` | `0.2.5` | MIT OR Apache-2.0 | MIT |
| `imagesize` | `0.13.0` | MIT | MIT |
| `imagesize` | `0.14.0` | MIT | MIT |
| `imgref` | `1.12.3` | CC0-1.0 OR Apache-2.0 | Apache-2.0 |
| `indexmap` | `1.9.3` | Apache-2.0 OR MIT | MIT |
| `indexmap` | `2.15.0` | Apache-2.0 OR MIT | MIT |
| `infer` | `0.19.0` | MIT | MIT |
| `infer` | `0.22.0` | MIT | MIT |
| `inout` | `0.2.6` | MIT OR Apache-2.0 | MIT |
| `is-docker` | `0.2.0` | MIT | MIT |
| `is-wsl` | `0.4.0` | MIT | MIT |
| `itertools` | `0.14.0` | MIT OR Apache-2.0 | MIT |
| `itoa` | `1.0.19` | MIT OR Apache-2.0 | MIT |
| `javascriptcore-rs` | `2.1.0` | MIT | MIT |
| `javascriptcore-rs-sys` | `2.1.0` | MIT | MIT |
| `json-patch` | `5.0.0` | MIT/Apache-2.0 | MIT |
| `jsonptr` | `0.8.2` | MIT OR Apache-2.0 | MIT |
| `jxl-bitstream` | `1.1.0` | MIT OR Apache-2.0 | MIT |
| `jxl-coding` | `1.0.1` | MIT OR Apache-2.0 | MIT |
| `jxl-color` | `0.11.0` | MIT OR Apache-2.0 | MIT |
| `jxl-frame` | `0.13.3` | MIT OR Apache-2.0 | MIT |
| `jxl-grid` | `0.6.2` | MIT OR Apache-2.0 | MIT |
| `jxl-image` | `0.13.0` | MIT OR Apache-2.0 | MIT |
| `jxl-jbr` | `0.2.1` | MIT OR Apache-2.0 | MIT |
| `jxl-modular` | `0.11.3` | MIT OR Apache-2.0 | MIT |
| `jxl-oxide` | `0.12.6` | MIT OR Apache-2.0 | MIT |
| `jxl-oxide-common` | `1.0.0` | MIT OR Apache-2.0 | MIT |
| `jxl-render` | `0.12.4` | MIT OR Apache-2.0 | MIT |
| `jxl-threadpool` | `1.0.0` | MIT OR Apache-2.0 | MIT |
| `jxl-vardct` | `0.11.1` | MIT OR Apache-2.0 | MIT |
| `kamadak-exif` | `0.6.2` | BSD-2-Clause | BSD-2-Clause |
| `keyboard-types` | `0.8.3` | MIT OR Apache-2.0 | MIT |
| `krilla` | `0.8.2` | MIT OR Apache-2.0 | MIT |
| `krilla-svg` | `0.8.1` | MIT OR Apache-2.0 | MIT |
| `kurbo` | `0.11.3` | Apache-2.0 OR MIT | MIT |
| `kurbo` | `0.13.2` | Apache-2.0 OR MIT | MIT |
| `lazy_static` | `1.5.1` | MIT OR Apache-2.0 | MIT |
| `leb128` | `0.2.7` | MIT OR Apache-2.0 | MIT |
| `libbz2-rs-sys` | `0.2.7` | bzip2-1.0.6 | bzip2-1.0.6 |
| `libc` | `0.2.191` | MIT OR Apache-2.0 | MIT |
| `libdbus-sys` | `0.2.7` | Apache-2.0/MIT | MIT |
| `libdeflate-sys` | `1.27.1` | Apache-2.0 | Apache-2.0 |
| `libdeflater` | `1.27.1` | Apache-2.0 | Apache-2.0 |
| `libflac-sys` | `0.3.4` | BSD-3-Clause | BSD-3-Clause |
| `libm` | `0.2.16` | MIT | MIT |
| `libwebp-sys` | `0.9.6` | MIT | MIT |
| `linear-srgb` | `0.6.15` | MIT OR Apache-2.0 | MIT |
| `linebender_resource_handle` | `0.1.1` | Apache-2.0 OR MIT | MIT |
| `linked-hash-map` | `0.5.6` | MIT/Apache-2.0 | MIT |
| `linux-raw-sys` | `0.12.1` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT |
| `lipsum` | `0.9.1` | MIT | MIT |
| `litemap` | `0.8.3` | Unicode-3.0 | Unicode-3.0 |
| `lock_api` | `0.4.14` | MIT OR Apache-2.0 | MIT |
| `log` | `0.4.35` | MIT OR Apache-2.0 | MIT |
| `loop9` | `0.1.5` | MIT | MIT |
| `lopdf` | `0.48.0` | MIT | MIT |
| `magemath` | `0.1.1` | MIT OR Apache-2.0 | MIT |
| `magetypes` | `0.9.33` | MIT OR Apache-2.0 | MIT |
| `markup5ever` | `0.40.0` | MIT OR Apache-2.0 | MIT |
| `maybe-rayon` | `0.1.1` | MIT | MIT |
| `md-5` | `0.11.0` | MIT OR Apache-2.0 | MIT |
| `memchr` | `2.8.4` | Unlicense OR MIT | MIT |
| `memmap2` | `0.9.12` | MIT OR Apache-2.0 | MIT |
| `memoffset` | `0.9.1` | MIT | MIT |
| `mime` | `0.3.18` | MIT OR Apache-2.0 | MIT |
| `miniz_oxide` | `0.8.9` | MIT OR Zlib OR Apache-2.0 | MIT |
| `miniz_oxide` | `0.9.1` | MIT OR Zlib OR Apache-2.0 | MIT |
| `moxcms` | `0.8.2` | BSD-3-Clause OR Apache-2.0 | Apache-2.0 |
| `mozjpeg` | `0.10.13` | IJG | IJG |
| `mozjpeg-sys` | `2.2.3` | IJG AND Zlib AND BSD-3-Clause | BSD-3-Clause AND IJG AND Zlib |
| `muda` | `0.22.3` | Apache-2.0 OR MIT | MIT |
| `mutate_once` | `0.1.2` | BSD-2-Clause | BSD-2-Clause |
| `new_debug_unreachable` | `1.0.6` | MIT | MIT |
| `no_std_io2` | `0.9.4` | Apache-2.0 OR MIT | MIT |
| `nom` | `8.0.0` | MIT | MIT |
| `num-bigint` | `0.4.8` | MIT OR Apache-2.0 | MIT |
| `num-complex` | `0.4.6` | MIT OR Apache-2.0 | MIT |
| `num-conv` | `0.2.2` | MIT OR Apache-2.0 | MIT |
| `num-integer` | `0.1.47` | MIT OR Apache-2.0 | MIT |
| `num-rational` | `0.4.2` | MIT OR Apache-2.0 | MIT |
| `num-traits` | `0.2.19` | MIT OR Apache-2.0 | MIT |
| `ogg_next_sys` | `0.1.5` | BSD-3-Clause | BSD-3-Clause |
| `once_cell` | `1.21.4` | MIT OR Apache-2.0 | MIT |
| `open` | `5.4.5` | MIT | MIT |
| `option-ext` | `0.2.0` | MPL-2.0 | MPL-2.0 |
| `opusic-sys` | `0.7.9` | BSD-3-Clause | BSD-3-Clause |
| `ordered-float` | `5.5.1` | MIT | MIT |
| `ordered-stream` | `0.2.0` | MIT OR Apache-2.0 | MIT |
| `oxipng` | `10.2.1` | MIT | MIT |
| `palette` | `0.7.7` | MIT OR Apache-2.0 | MIT |
| `palette_math` | `0.7.7` | MIT OR Apache-2.0 | MIT |
| `pango` | `0.22.9` | MIT | MIT |
| `pango-sys` | `0.22.11` | MIT | MIT |
| `parking` | `2.2.1` | Apache-2.0 OR MIT | MIT |
| `parking_lot` | `0.12.5` | MIT OR Apache-2.0 | MIT |
| `parking_lot_core` | `0.9.12` | MIT OR Apache-2.0 | MIT |
| `pdf-writer` | `0.12.1` | MIT OR Apache-2.0 | MIT |
| `pdf-writer` | `0.15.0` | MIT OR Apache-2.0 | MIT |
| `peniko` | `0.6.1` | Apache-2.0 OR MIT | MIT |
| `percent-encoding` | `2.3.2` | MIT OR Apache-2.0 | MIT |
| `phf` | `0.13.1` | MIT | MIT |
| `phf` | `0.14.0` | MIT | MIT |
| `phf_generator` | `0.13.1` | MIT | MIT |
| `phf_generator` | `0.14.0` | MIT | MIT |
| `phf_shared` | `0.13.1` | MIT | MIT |
| `phf_shared` | `0.14.0` | MIT | MIT |
| `pic-scale` | `0.7.17` | BSD-3-Clause OR Apache-2.0 | Apache-2.0 |
| `pico-args` | `0.5.0` | MIT | MIT |
| `pin-project-lite` | `0.2.19` | Apache-2.0 OR MIT | MIT |
| `piper` | `0.2.5` | MIT OR Apache-2.0 | MIT |
| `plist` | `1.10.5` | MIT | MIT |
| `png` | `0.17.16` | MIT OR Apache-2.0 | MIT |
| `png` | `0.18.1` | MIT OR Apache-2.0 | MIT |
| `polling` | `3.12.0` | Apache-2.0 OR MIT | MIT |
| `polycool` | `0.4.0` | MIT OR Apache-2.0 | MIT |
| `portable-atomic` | `1.15.0` | Apache-2.0 OR MIT | MIT |
| `postcard` | `1.2.0` | MIT OR Apache-2.0 | MIT |
| `potential_utf` | `0.1.6` | Unicode-3.0 | Unicode-3.0 |
| `powerfmt` | `0.2.1` | MIT OR Apache-2.0 | MIT |
| `ppv-lite86` | `0.2.21` | MIT OR Apache-2.0 | MIT |
| `precomputed-hash` | `0.1.1` | MIT | MIT |
| `primal-check` | `0.3.4` | MIT OR Apache-2.0 | MIT |
| `proc-macro-crate` | `3.5.0` | MIT OR Apache-2.0 | MIT |
| `proc-macro2` | `1.0.107` | MIT OR Apache-2.0 | MIT |
| `profiling` | `1.0.18` | MIT OR Apache-2.0 | MIT |
| `psm` | `0.1.32` | MIT OR Apache-2.0 | MIT |
| `pxfm` | `0.2.2` | BSD-3-Clause OR Apache-2.0 | Apache-2.0 |
| `quantette` | `0.6.0` | MIT OR Apache-2.0 | MIT |
| `quick-error` | `2.0.1` | MIT/Apache-2.0 | MIT |
| `quick-xml` | `0.38.4` | MIT | MIT |
| `quick-xml` | `0.42.0` | MIT | MIT |
| `quote` | `1.0.47` | MIT OR Apache-2.0 | MIT |
| `radium` | `0.7.0` | MIT | MIT |
| `rand` | `0.10.5` | MIT OR Apache-2.0 | MIT |
| `rand` | `0.8.8` | MIT OR Apache-2.0 | MIT |
| `rand_chacha` | `0.3.1` | MIT OR Apache-2.0 | MIT |
| `rand_core` | `0.10.1` | MIT OR Apache-2.0 | MIT |
| `rand_core` | `0.6.4` | MIT OR Apache-2.0 | MIT |
| `rand_xoshiro` | `0.8.2` | MIT OR Apache-2.0 | MIT |
| `rangemap` | `1.9.0` | MIT/Apache-2.0 | MIT |
| `rav1d` | `1.1.0` | BSD-2-Clause | BSD-2-Clause |
| `rav1e` | `0.8.1` | BSD-2-Clause | BSD-2-Clause |
| `ravif` | `0.13.0` | BSD-3-Clause | BSD-3-Clause |
| `raw-cpuid` | `11.6.0` | MIT | MIT |
| `raw-window-handle` | `0.6.2` | MIT OR Apache-2.0 OR Zlib | MIT |
| `rayon` | `1.12.0` | MIT OR Apache-2.0 | MIT |
| `rayon-core` | `1.13.0` | MIT OR Apache-2.0 | MIT |
| `read-fonts` | `0.39.2` | MIT OR Apache-2.0 | MIT |
| `read-fonts` | `0.47.0` | MIT OR Apache-2.0 | MIT |
| `ref-cast` | `1.0.27` | MIT OR Apache-2.0 | MIT |
| `regex` | `1.13.2` | MIT OR Apache-2.0 | MIT |
| `regex-automata` | `0.4.19` | MIT OR Apache-2.0 | MIT |
| `regex-lite` | `0.1.9` | MIT OR Apache-2.0 | MIT |
| `regex-syntax` | `0.8.12` | MIT OR Apache-2.0 | MIT |
| `resvg` | `0.45.1` | Apache-2.0 OR MIT | MIT |
| `resvg` | `0.47.0` | Apache-2.0 OR MIT | MIT |
| `rfd` | `0.18.0` | MIT | MIT |
| `rgb` | `0.8.53` | MIT | MIT |
| `ring` | `0.17.14` | Apache-2.0 AND ISC | Apache-2.0 AND ISC |
| `roman-numerals-rs` | `3.1.0` | 0BSD OR CC0-1.0 | 0BSD |
| `roxmltree` | `0.20.0` | MIT OR Apache-2.0 | MIT |
| `roxmltree` | `0.21.3` | MIT OR Apache-2.0 | MIT |
| `rust_decimal` | `1.43.0` | MIT | MIT |
| `rustc-hash` | `2.1.5` | Apache-2.0 OR MIT | MIT |
| `rustfft` | `6.4.1` | MIT OR Apache-2.0 | MIT |
| `rustix` | `1.1.6` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT |
| `rustls` | `0.23.49` | Apache-2.0 OR ISC OR MIT | MIT |
| `rustls-pki-types` | `1.16.0` | MIT OR Apache-2.0 | MIT |
| `rustls-webpki` | `0.103.17` | ISC | ISC |
| `rustybuzz` | `0.20.1` | MIT | MIT |
| `ryu` | `1.0.23` | Apache-2.0 OR BSL-1.0 | Apache-2.0 |
| `safe_unaligned_simd` | `0.2.5` | MIT OR Apache-2.0 | MIT |
| `same-file` | `1.0.6` | Unlicense/MIT | MIT |
| `schemars` | `0.8.22` | MIT | MIT |
| `scopeguard` | `1.2.0` | MIT OR Apache-2.0 | MIT |
| `selectors` | `0.41.0` | MPL-2.0 | MPL-2.0 |
| `semver` | `1.0.28` | MIT OR Apache-2.0 | MIT |
| `serde` | `1.0.230` | MIT OR Apache-2.0 | MIT |
| `serde-untagged` | `0.1.9` | MIT OR Apache-2.0 | MIT |
| `serde_core` | `1.0.230` | MIT OR Apache-2.0 | MIT |
| `serde_derive_internals` | `0.29.1` | MIT OR Apache-2.0 | MIT |
| `serde_json` | `1.0.157` | MIT OR Apache-2.0 | MIT |
| `serde_path_to_error` | `0.1.20` | MIT OR Apache-2.0 | MIT |
| `serde_spanned` | `0.6.9` | MIT OR Apache-2.0 | MIT |
| `serde_spanned` | `1.1.3` | MIT OR Apache-2.0 | MIT |
| `serde_with` | `3.25.0` | MIT OR Apache-2.0 | MIT |
| `serde_yaml` | `0.9.34+deprecated` | MIT OR Apache-2.0 | MIT |
| `serialize-to-javascript` | `0.1.2` | MIT OR Apache-2.0 | MIT |
| `servo_arc` | `0.5.0` | MIT OR Apache-2.0 | MIT |
| `sha2` | `0.11.3` | MIT OR Apache-2.0 | MIT |
| `signal-hook-registry` | `1.4.9` | MIT OR Apache-2.0 | MIT |
| `simd-adler32` | `0.3.10` | MIT | MIT |
| `simdutf8` | `0.1.5` | MIT OR Apache-2.0 | MIT |
| `simplecss` | `0.2.2` | Apache-2.0 OR MIT | MIT |
| `siphasher` | `1.0.5` | MIT OR Apache-2.0 | MIT |
| `skrifa` | `0.42.1` | MIT OR Apache-2.0 | MIT |
| `skrifa` | `0.50.0` | MIT OR Apache-2.0 | MIT |
| `slab` | `0.4.12` | MIT | MIT |
| `slotmap` | `1.1.1` | Zlib | Zlib |
| `smallvec` | `1.16.7` | MIT OR Apache-2.0 | MIT |
| `soup3` | `0.9.0` | MIT | MIT |
| `soup3-sys` | `0.9.0` | MIT | MIT |
| `spin` | `0.9.9` | MIT | MIT |
| `stable_deref_trait` | `1.2.1` | MIT OR Apache-2.0 | MIT |
| `stacker` | `0.1.25` | MIT OR Apache-2.0 | MIT |
| `strength_reduce` | `0.2.4` | MIT OR Apache-2.0 | MIT |
| `strict-num` | `0.1.1` | MIT | MIT |
| `string_cache` | `0.11.0` | MIT OR Apache-2.0 | MIT |
| `stringprep` | `0.1.5` | MIT/Apache-2.0 | MIT |
| `strsim` | `0.11.1` | MIT | MIT |
| `strum` | `0.26.3` | MIT | MIT |
| `strum` | `0.27.2` | MIT | MIT |
| `subsetter` | `0.2.6` | MIT OR Apache-2.0 | MIT |
| `subtle` | `2.6.1` | BSD-3-Clause | BSD-3-Clause |
| `svg2pdf` | `0.13.0` | MIT OR Apache-2.0 | MIT |
| `svgtypes` | `0.15.3` | Apache-2.0 OR MIT | MIT |
| `svgtypes` | `0.16.2` | Apache-2.0 OR MIT | MIT |
| `symphonia` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-adapter-libopus` | `0.3.0` | MIT OR Apache-2.0 | MIT |
| `symphonia-bundle-flac` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-bundle-mp3` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-codec-aac` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-codec-adpcm` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-codec-alac` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-codec-pcm` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-codec-vorbis` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-common` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-core` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-format-caf` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-format-isomp4` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-format-mkv` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-format-ogg` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-format-riff` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `symphonia-metadata` | `0.6.1` | MPL-2.0 | MPL-2.0 |
| `syn` | `2.0.119` | MIT OR Apache-2.0 | MIT |
| `syn` | `3.0.10` | MIT OR Apache-2.0 | MIT |
| `synstructure` | `0.14.0` | MIT | MIT |
| `syntect` | `5.3.0` | MIT | MIT |
| `tao` | `0.38.0` | Apache-2.0 | Apache-2.0 |
| `tap` | `1.0.1` | MIT | MIT |
| `tauri` | `2.13.1` | Apache-2.0 OR MIT | MIT |
| `tauri-codegen` | `2.8.1` | Apache-2.0 OR MIT | MIT |
| `tauri-plugin-dialog` | `2.9.0` | Apache-2.0 OR MIT | MIT |
| `tauri-plugin-fs` | `2.8.0` | Apache-2.0 OR MIT | MIT |
| `tauri-plugin-opener` | `2.7.3` | Apache-2.0 OR MIT | MIT |
| `tauri-runtime` | `2.13.1` | Apache-2.0 OR MIT | MIT |
| `tauri-runtime-wry` | `2.14.0` | Apache-2.0 OR MIT | MIT |
| `tauri-utils` | `2.11.1` | Apache-2.0 OR MIT | MIT |
| `tendril` | `0.5.1` | MIT OR Apache-2.0 | MIT |
| `thin-vec` | `0.2.21` | MIT OR Apache-2.0 | MIT |
| `thiserror` | `2.0.21` | MIT OR Apache-2.0 | MIT |
| `tiff` | `0.11.3` | MIT | MIT |
| `time` | `0.3.55` | MIT OR Apache-2.0 | MIT |
| `time-core` | `0.1.9` | MIT OR Apache-2.0 | MIT |
| `tiny-skia` | `0.11.4` | BSD-3-Clause | BSD-3-Clause |
| `tiny-skia` | `0.12.0` | BSD-3-Clause | BSD-3-Clause |
| `tiny-skia-path` | `0.11.4` | BSD-3-Clause | BSD-3-Clause |
| `tiny-skia-path` | `0.12.0` | BSD-3-Clause | BSD-3-Clause |
| `tinystr` | `0.8.5` | Unicode-3.0 | Unicode-3.0 |
| `tinyvec` | `1.13.3` | Zlib OR Apache-2.0 OR MIT | MIT |
| `to_method` | `1.1.0` | CC0-1.0 | CC0-1.0 |
| `tokio` | `1.54.2` | MIT | MIT |
| `toml` | `0.8.23` | MIT OR Apache-2.0 | MIT |
| `toml` | `1.2.3+spec-1.1.0` | MIT OR Apache-2.0 | MIT |
| `toml_datetime` | `0.6.11` | MIT OR Apache-2.0 | MIT |
| `toml_datetime` | `1.1.3+spec-1.1.0` | MIT OR Apache-2.0 | MIT |
| `toml_edit` | `0.22.27` | MIT OR Apache-2.0 | MIT |
| `toml_edit` | `0.25.22+spec-1.1.0` | MIT OR Apache-2.0 | MIT |
| `toml_parser` | `1.1.7+spec-1.1.0` | MIT OR Apache-2.0 | MIT |
| `toml_write` | `0.1.2` | MIT OR Apache-2.0 | MIT |
| `toml_writer` | `1.2.0+spec-1.1.0` | MIT OR Apache-2.0 | MIT |
| `tracing` | `0.1.45` | MIT | MIT |
| `tracing-core` | `0.1.37` | MIT | MIT |
| `transpose` | `0.2.3` | MIT OR Apache-2.0 | MIT |
| `ttf-parser` | `0.25.1` | MIT OR Apache-2.0 | MIT |
| `two-face` | `0.4.5` | MIT OR Apache-2.0 | MIT |
| `typed-arena` | `2.0.2` | MIT | MIT |
| `typed-path` | `0.13.0` | MIT OR Apache-2.0 | MIT |
| `typeid` | `1.0.3` | MIT OR Apache-2.0 | MIT |
| `typenum` | `1.20.1` | MIT OR Apache-2.0 | MIT |
| `typst` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-assets` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-eval` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-html` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-layout` (değiştirildi: `vendor/typst-layout/PATHFINDER.md`) | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-library` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-pdf` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-realize` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-svg` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-syntax` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-timing` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `typst-utils` | `0.15.1` | Apache-2.0 | Apache-2.0 |
| `unic-langid` | `0.9.6` | MIT OR Apache-2.0 | MIT |
| `unic-langid-impl` | `0.9.6` | MIT OR Apache-2.0 | MIT |
| `unic-langid-macros` | `0.9.6` | MIT OR Apache-2.0 | MIT |
| `unicode-bidi` | `0.3.18` | MIT OR Apache-2.0 | MIT |
| `unicode-bidi-mirroring` | `0.4.0` | MIT/Apache-2.0 | MIT |
| `unicode-ccc` | `0.4.0` | MIT/Apache-2.0 | MIT |
| `unicode-ident` | `1.0.27` | (MIT OR Apache-2.0) AND Unicode-3.0 | MIT AND Unicode-3.0 |
| `unicode-math-class` | `0.1.0` | MIT OR Apache-2.0 | MIT |
| `unicode-normalization` | `0.1.26` | (MIT OR Apache-2.0) AND Unicode-3.0 | MIT AND Unicode-3.0 |
| `unicode-properties` | `0.1.5` | (MIT OR Apache-2.0) AND Unicode-3.0 | MIT AND Unicode-3.0 |
| `unicode-script` | `0.5.9` | MIT OR Apache-2.0 | MIT |
| `unicode-segmentation` | `1.14.0` | MIT OR Apache-2.0 | MIT |
| `unicode-vo` | `0.1.0` | MIT/Apache-2.0 | MIT |
| `unsafe-libyaml` | `0.2.11` | MIT | MIT |
| `unscanny` | `0.1.0` | MIT OR Apache-2.0 | MIT |
| `untrusted` | `0.9.0` | ISC | ISC |
| `ureq` | `3.6.0` | MIT OR Apache-2.0 | MIT |
| `ureq-proto` | `0.7.2` | MIT OR Apache-2.0 | MIT |
| `url` | `2.5.9` | MIT OR Apache-2.0 | MIT |
| `urlpattern` | `0.6.0` | MIT | MIT |
| `usvg` | `0.45.1` | Apache-2.0 OR MIT | MIT |
| `usvg` | `0.47.0` | Apache-2.0 OR MIT | MIT |
| `utf16_iter` | `1.1.0` | Apache-2.0 OR MIT | MIT |
| `utf8-zero` | `0.8.1` | MIT OR Apache-2.0 | MIT |
| `utf8_iter` | `1.1.0` | Apache-2.0 OR MIT | MIT |
| `utf_types` | `1.0.0` | Apache-2.0 OR MIT | MIT |
| `uuid` | `1.29.3` | Apache-2.0 OR MIT | MIT |
| `v_frame` | `0.3.9` | BSD-2-Clause | BSD-2-Clause |
| `vello_common` | `0.0.8` | Apache-2.0 OR MIT | MIT |
| `vello_common` | `0.4.0` | Apache-2.0 OR MIT | MIT |
| `vello_cpu` | `0.0.8` | Apache-2.0 OR MIT | MIT |
| `vello_cpu` | `0.4.0` | Apache-2.0 OR MIT | MIT |
| `vorbis_rs` | `0.5.6` | BSD-3-Clause | BSD-3-Clause |
| `walkdir` | `2.5.1` | Unlicense/MIT | MIT |
| `wasmi` | `1.1.0` | MIT/Apache-2.0 | MIT |
| `wasmi_collections` | `1.1.0` | MIT/Apache-2.0 | MIT |
| `wasmi_core` | `1.1.0` | MIT/Apache-2.0 | MIT |
| `wasmi_ir` | `1.1.0` | MIT/Apache-2.0 | MIT |
| `wasmparser` | `0.239.0` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | MIT |
| `web-time` | `1.1.0` | MIT OR Apache-2.0 | MIT |
| `web_atoms` | `0.3.0` | MIT OR Apache-2.0 | MIT |
| `webkit2gtk` | `3.1.0` | MIT | MIT |
| `webkit2gtk-sys` | `3.1.0` | MIT | MIT |
| `webp` | `0.3.1` | MIT OR Apache-2.0 | MIT |
| `webpki-roots` | `1.0.12` | CDLA-Permissive-2.0 | CDLA-Permissive-2.0 |
| `weezl` | `0.1.12` | MIT OR Apache-2.0 | MIT |
| `weezl` | `0.2.1` | MIT OR Apache-2.0 | MIT |
| `whereat` | `0.1.5` | MIT OR Apache-2.0 | MIT |
| `wide` | `1.8.0` | Zlib OR Apache-2.0 OR MIT | MIT |
| `winnow` | `0.7.15` | MIT | MIT |
| `winnow` | `1.0.5` | MIT | MIT |
| `write-fonts` | `0.48.1` | MIT OR Apache-2.0 | MIT |
| `write16` | `1.0.0` | Apache-2.0 OR MIT | MIT |
| `writeable` | `0.6.4` | Unicode-3.0 | Unicode-3.0 |
| `wry` | `0.58.2` | Apache-2.0 OR MIT | MIT |
| `wyz` | `0.5.1` | MIT | MIT |
| `x11` | `2.21.0` | MIT | MIT |
| `x11-dl` | `2.21.0` | MIT | MIT |
| `xmlwriter` | `0.1.0` | MIT | MIT |
| `xmp-writer` | `0.3.4` | MIT OR Apache-2.0 | MIT |
| `y4m` | `0.8.0` | MIT | MIT |
| `yaml-rust` | `0.4.5` | MIT/Apache-2.0 | MIT |
| `yoke` | `0.8.4` | Unicode-3.0 | Unicode-3.0 |
| `yuv` | `0.8.23` | BSD-3-Clause OR Apache-2.0 | Apache-2.0 |
| `zbus` | `5.19.0` | MIT | MIT |
| `zbus_names` | `4.3.5` | MIT | MIT |
| `zcheapstr` | `1.4.0` | MIT | MIT |
| `zenpixels` | `0.6.0` | Apache-2.0 OR MIT | MIT |
| `zerocopy` | `0.7.35` | BSD-2-Clause OR Apache-2.0 OR MIT | MIT |
| `zerocopy` | `0.8.66` | BSD-2-Clause OR Apache-2.0 OR MIT | MIT |
| `zerofrom` | `0.1.8` | Unicode-3.0 | Unicode-3.0 |
| `zeroize` | `1.9.2` | Apache-2.0 OR MIT | MIT |
| `zerotrie` | `0.2.5` | Unicode-3.0 | Unicode-3.0 |
| `zerovec` | `0.11.9` | Unicode-3.0 | Unicode-3.0 |
| `zip` | `9.10.1` | MIT | MIT |
| `zlib-rs` | `0.6.10` | Zlib | Zlib |
| `zmij` | `1.0.23` | MIT | MIT |
| `zune-core` | `0.4.12` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zune-core` | `0.5.5` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zune-heic` | `0.5.1` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zune-inflate` | `0.2.55` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zune-isobmff` | `0.5.0` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zune-jpeg` | `0.4.21` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zune-jpeg` | `0.5.17` | MIT OR Apache-2.0 OR Zlib | MIT |
| `zvariant` | `5.15.1` | MIT | MIT |
| `zvariant_utils` | `4.2.0` | MIT | MIT |

## 4. Yalnızca Derleme / Test / Diğer Hedef Bağımlılıkları (224 Cargo + 181 npm + 2 araç — Dağıtılmaz)

<details>
<summary>Tam derleme/test bağımlılık listesi (son kullanıcı ikilisine girmez)</summary>

| Ekosistem | Paket | Sürüm | Lisans |
|---|---|---|---|
| cargo | `ar_archive_writer` | `0.5.5` | Apache-2.0 WITH LLVM-exception |
| cargo | `arbitrary` | `1.5.0` | MIT OR Apache-2.0 |
| cargo | `archmage-macros` | `0.9.33` | MIT OR Apache-2.0 |
| cargo | `arg_enum_proc_macro` | `0.3.4` | MIT |
| cargo | `async-recursion` | `1.2.0` | MIT OR Apache-2.0 |
| cargo | `async-trait` | `0.1.92` | MIT OR Apache-2.0 |
| cargo | `atomig-macro` | `0.4.0` | MIT/Apache-2.0 |
| cargo | `autocfg` | `1.5.2` | Apache-2.0 OR MIT |
| cargo | `base64` | `0.21.7` | MIT OR Apache-2.0 |
| cargo | `block2` | `0.6.2` | MIT |
| cargo | `built` | `0.8.1` | MIT |
| cargo | `bytemuck_derive` | `1.12.1` | Zlib OR Apache-2.0 OR MIT |
| cargo | `cargo_toml` | `1.0.1` | Apache-2.0 OR MIT |
| cargo | `cc` | `1.15.0` | MIT OR Apache-2.0 |
| cargo | `cesu8` | `1.1.0` | Apache-2.0/MIT |
| cargo | `cfg-expr` | `0.20.11` | MIT OR Apache-2.0 |
| cargo | `cfg_aliases` | `0.2.2` | MIT |
| cargo | `cmake` | `0.1.58` | MIT OR Apache-2.0 |
| cargo | `combine` | `4.6.10` | MIT |
| cargo | `comemo-macros` | `0.5.1` | MIT OR Apache-2.0 |
| cargo | `core-foundation` | `0.10.1` | MIT OR Apache-2.0 |
| cargo | `core-foundation-sys` | `0.8.7` | MIT OR Apache-2.0 |
| cargo | `core-graphics` | `0.25.0` | MIT OR Apache-2.0 |
| cargo | `core-graphics-types` | `0.2.0` | MIT OR Apache-2.0 |
| cargo | `crunchy` | `0.2.4` | MIT |
| cargo | `cssparser-macros` | `0.7.1` | MPL-2.0 |
| cargo | `darling_macro` | `0.24.1` | MIT |
| cargo | `derive_more-impl` | `2.1.1` | MIT |
| cargo | `dispatch2` | `0.3.1` | Zlib OR Apache-2.0 OR MIT |
| cargo | `displaydoc` | `0.2.7` | MIT OR Apache-2.0 |
| cargo | `dlopen2_derive` | `0.4.3` | MIT |
| cargo | `embed-resource` | `3.0.12` | MIT |
| cargo | `embed_plist` | `1.2.2` | MIT OR Apache-2.0 |
| cargo | `enum-ordinalize-derive` | `4.4.2` | MIT |
| cargo | `enumflags2_derive` | `0.7.12` | MIT OR Apache-2.0 |
| cargo | `equator-macro` | `0.4.2` | MIT |
| cargo | `fearless_simd_macros` | `0.1.0` | Apache-2.0 OR MIT |
| cargo | `find-msvc-tools` | `0.1.18` | MIT OR Apache-2.0 |
| cargo | `foreign-types` | `0.5.0` | MIT/Apache-2.0 |
| cargo | `foreign-types-macros` | `0.2.4` | MIT/Apache-2.0 |
| cargo | `foreign-types-shared` | `0.3.1` | MIT/Apache-2.0 |
| cargo | `futures-macro` | `0.3.34` | MIT OR Apache-2.0 |
| cargo | `futures-sink` | `0.3.34` | MIT OR Apache-2.0 |
| cargo | `glib-macros` | `0.22.11` | MIT |
| cargo | `glifo` | `0.1.1` | Apache-2.0 OR MIT |
| cargo | `glifo` | `0.5.0` | Apache-2.0 OR MIT |
| cargo | `gtk3-macros` | `0.19.0` | MIT |
| cargo | `hermit-abi` | `0.5.3` | MIT OR Apache-2.0 |
| cargo | `http-body` | `1.1.0` | MIT |
| cargo | `http-body-util` | `0.1.5` | MIT |
| cargo | `hyper` | `1.13.1` | MIT |
| cargo | `hyper-util` | `0.1.22` | MIT |
| cargo | `interpolate_name` | `0.2.4` | MIT |
| cargo | `ipnet` | `2.12.3` | MIT OR Apache-2.0 |
| cargo | `jni` | `0.21.1` | MIT/Apache-2.0 |
| cargo | `jni-sys` | `0.3.1` | MIT OR Apache-2.0 |
| cargo | `jni-sys` | `0.4.1` | MIT OR Apache-2.0 |
| cargo | `jni-sys-macros` | `0.4.1` | MIT OR Apache-2.0 |
| cargo | `jobserver` | `0.1.36` | MIT OR Apache-2.0 |
| cargo | `js-sys` | `0.3.107` | MIT OR Apache-2.0 |
| cargo | `libappindicator` | `0.10.0` | Apache-2.0 OR MIT |
| cargo | `libappindicator-sys` | `0.10.0` | Apache-2.0 OR MIT |
| cargo | `libfuzzer-sys` | `0.4.13` | (MIT OR Apache-2.0) AND NCSA |
| cargo | `libloading` | `0.9.1` | ISC |
| cargo | `libredox` | `0.1.25` | MIT |
| cargo | `link-section` | `0.19.5` | Apache-2.0 OR MIT |
| cargo | `mio` | `1.2.6` | MIT |
| cargo | `multiversion_no_op` | `1.0.0` | Apache-2.0 OR MIT |
| cargo | `nasm-rs` | `0.3.2` | MIT OR Apache-2.0 |
| cargo | `ndk` | `0.9.0` | MIT OR Apache-2.0 |
| cargo | `ndk-context` | `0.1.1` | MIT OR Apache-2.0 |
| cargo | `ndk-sys` | `0.6.0+11769913` | MIT OR Apache-2.0 |
| cargo | `nix` | `0.32.0` | MIT |
| cargo | `noop_proc_macro` | `0.3.0` | MIT |
| cargo | `num-derive` | `0.4.2` | MIT OR Apache-2.0 |
| cargo | `num_enum` | `0.7.6` | BSD-3-Clause OR MIT OR Apache-2.0 |
| cargo | `num_enum_derive` | `0.7.6` | BSD-3-Clause OR MIT OR Apache-2.0 |
| cargo | `objc2` | `0.6.5` | MIT |
| cargo | `objc2-app-kit` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-cloud-kit` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-core-data` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-core-foundation` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-core-graphics` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-core-image` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-core-location` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-core-text` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-encode` | `4.1.0` | MIT |
| cargo | `objc2-exception-helper` | `0.1.1` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-foundation` | `0.3.2` | MIT |
| cargo | `objc2-io-surface` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-quartz-core` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-ui-kit` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-uniform-type-identifiers` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-user-notifications` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `objc2-web-kit` | `0.3.2` | Zlib OR Apache-2.0 OR MIT |
| cargo | `object` | `0.39.1` | Apache-2.0 OR MIT |
| cargo | `palette_derive` | `0.7.7` | MIT OR Apache-2.0 |
| cargo | `paste` | `1.0.15` | MIT OR Apache-2.0 |
| cargo | `pastey` | `0.1.1` | MIT OR Apache-2.0 |
| cargo | `phf_codegen` | `0.14.0` | MIT |
| cargo | `phf_macros` | `0.13.1` | MIT |
| cargo | `phf_macros` | `0.14.0` | MIT |
| cargo | `pkg-config` | `0.3.34` | MIT OR Apache-2.0 |
| cargo | `proc-macro-hack` | `0.5.20+deprecated` | MIT OR Apache-2.0 |
| cargo | `profiling-procmacros` | `1.0.18` | MIT OR Apache-2.0 |
| cargo | `r-efi` | `5.3.0` | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| cargo | `r-efi` | `7.2.0` | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| cargo | `rand` | `0.9.5` | MIT OR Apache-2.0 |
| cargo | `rand_chacha` | `0.9.0` | MIT OR Apache-2.0 |
| cargo | `rand_core` | `0.9.5` | MIT OR Apache-2.0 |
| cargo | `read-fonts` | `0.46.0` | MIT OR Apache-2.0 |
| cargo | `redox_syscall` | `0.5.18` | MIT |
| cargo | `redox_users` | `0.5.3` | MIT |
| cargo | `ref-cast-impl` | `1.0.27` | MIT OR Apache-2.0 |
| cargo | `reqwest` | `0.13.5` | MIT OR Apache-2.0 |
| cargo | `rustc_version` | `0.4.1` | MIT OR Apache-2.0 |
| cargo | `rustversion` | `1.0.23` | MIT OR Apache-2.0 |
| cargo | `schemars_derive` | `0.8.22` | MIT |
| cargo | `serde_derive` | `1.0.230` | MIT OR Apache-2.0 |
| cargo | `serde_repr` | `0.1.21` | MIT OR Apache-2.0 |
| cargo | `serde_with_macros` | `3.25.0` | MIT OR Apache-2.0 |
| cargo | `serialize-to-javascript-impl` | `0.1.2` | MIT OR Apache-2.0 |
| cargo | `shlex` | `2.0.1` | MIT OR Apache-2.0 |
| cargo | `simd_helpers` | `0.1.1` | MIT |
| cargo | `skrifa` | `0.49.0` | MIT OR Apache-2.0 |
| cargo | `socket2` | `0.6.7` | MIT OR Apache-2.0 |
| cargo | `static_vcruntime` | `3.0.0` | MIT OR Apache-2.0 OR Zlib |
| cargo | `string_cache_codegen` | `0.11.2` | MIT OR Apache-2.0 |
| cargo | `strum_macros` | `0.26.4` | MIT |
| cargo | `strum_macros` | `0.27.2` | MIT |
| cargo | `swift-rs` | `1.0.9` | MIT OR Apache-2.0 |
| cargo | `sync_wrapper` | `1.0.3` | Apache-2.0 |
| cargo | `system-deps` | `7.0.8` | MIT OR Apache-2.0 |
| cargo | `system-deps` | `9.0.1` | MIT OR Apache-2.0 |
| cargo | `tao-macros` | `0.1.4` | MIT OR Apache-2.0 |
| cargo | `target-lexicon` | `0.13.5` | Apache-2.0 WITH LLVM-exception |
| cargo | `tauri-build` | `2.8.1` | Apache-2.0 OR MIT |
| cargo | `tauri-macros` | `2.8.1` | Apache-2.0 OR MIT |
| cargo | `tauri-plugin` | `2.8.1` | Apache-2.0 OR MIT |
| cargo | `tauri-winres` | `0.3.7` | MIT |
| cargo | `tempfile` | `3.27.0` | MIT OR Apache-2.0 |
| cargo | `thiserror` | `1.0.69` | MIT OR Apache-2.0 |
| cargo | `thiserror-impl` | `1.0.69` | MIT OR Apache-2.0 |
| cargo | `thiserror-impl` | `2.0.21` | MIT OR Apache-2.0 |
| cargo | `time-macros` | `0.2.32` | MIT OR Apache-2.0 |
| cargo | `tokio-util` | `0.7.20` | MIT |
| cargo | `tower` | `0.5.3` | MIT |
| cargo | `tower-http` | `0.6.11` | MIT |
| cargo | `tower-layer` | `0.3.3` | MIT |
| cargo | `tower-service` | `0.3.3` | MIT |
| cargo | `tracing-attributes` | `0.1.32` | MIT |
| cargo | `tray-icon` | `0.27.0` | MIT OR Apache-2.0 |
| cargo | `try-lock` | `0.2.5` | MIT |
| cargo | `typst-macros` | `0.15.1` | Apache-2.0 |
| cargo | `uds_windows` | `1.2.1` | MIT |
| cargo | `unic-langid-macros-impl` | `0.9.6` | MIT OR Apache-2.0 |
| cargo | `vello_common` | `0.0.9` | Apache-2.0 OR MIT |
| cargo | `version-compare` | `0.2.2` | MIT |
| cargo | `version_check` | `0.9.5` | MIT/Apache-2.0 |
| cargo | `vswhom` | `0.1.0` | MIT |
| cargo | `vswhom-sys` | `0.1.3` | MIT |
| cargo | `want` | `0.3.2` | MIT |
| cargo | `wasi` | `0.11.1+wasi-snapshot-preview1` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| cargo | `wasip2` | `1.0.4+wasi-0.2.12` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| cargo | `wasm-bindgen` | `0.2.130` | MIT OR Apache-2.0 |
| cargo | `wasm-bindgen-futures` | `0.4.80` | MIT OR Apache-2.0 |
| cargo | `wasm-bindgen-macro` | `0.2.130` | MIT OR Apache-2.0 |
| cargo | `wasm-bindgen-macro-support` | `0.2.130` | MIT OR Apache-2.0 |
| cargo | `wasm-bindgen-shared` | `0.2.130` | MIT OR Apache-2.0 |
| cargo | `wasm-streams` | `0.5.0` | MIT OR Apache-2.0 |
| cargo | `web-sys` | `0.3.107` | MIT OR Apache-2.0 |
| cargo | `webview2-com` | `0.39.1` | MIT |
| cargo | `webview2-com-macros` | `0.8.1` | MIT |
| cargo | `webview2-com-sys` | `0.39.1` | MIT |
| cargo | `winapi` | `0.3.9` | MIT/Apache-2.0 |
| cargo | `winapi-i686-pc-windows-gnu` | `0.4.0` | MIT/Apache-2.0 |
| cargo | `winapi-util` | `0.1.11` | Unlicense OR MIT |
| cargo | `winapi-x86_64-pc-windows-gnu` | `0.4.0` | MIT/Apache-2.0 |
| cargo | `winarm-cpufeatures` | `0.1.2` | MIT OR Apache-2.0 |
| cargo | `window-vibrancy` | `0.8.1` | Apache-2.0 OR MIT |
| cargo | `windows` | `0.62.2` | MIT OR Apache-2.0 |
| cargo | `windows-collections` | `0.3.2` | MIT OR Apache-2.0 |
| cargo | `windows-core` | `0.62.2` | MIT OR Apache-2.0 |
| cargo | `windows-future` | `0.3.2` | MIT OR Apache-2.0 |
| cargo | `windows-implement` | `0.60.2` | MIT OR Apache-2.0 |
| cargo | `windows-interface` | `0.59.3` | MIT OR Apache-2.0 |
| cargo | `windows-link` | `0.101.0` | MIT OR Apache-2.0 |
| cargo | `windows-link` | `0.2.1` | MIT OR Apache-2.0 |
| cargo | `windows-numerics` | `0.3.1` | MIT OR Apache-2.0 |
| cargo | `windows-result` | `0.4.1` | MIT OR Apache-2.0 |
| cargo | `windows-strings` | `0.5.1` | MIT OR Apache-2.0 |
| cargo | `windows-sys` | `0.101.0` | MIT OR Apache-2.0 |
| cargo | `windows-sys` | `0.45.0` | MIT OR Apache-2.0 |
| cargo | `windows-sys` | `0.52.0` | MIT OR Apache-2.0 |
| cargo | `windows-sys` | `0.61.2` | MIT OR Apache-2.0 |
| cargo | `windows-targets` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows-targets` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows-threading` | `0.2.1` | MIT OR Apache-2.0 |
| cargo | `windows-version` | `0.1.7` | MIT OR Apache-2.0 |
| cargo | `windows_aarch64_gnullvm` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_aarch64_gnullvm` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_aarch64_msvc` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_aarch64_msvc` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_i686_gnu` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_i686_gnu` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_i686_gnullvm` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_i686_msvc` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_i686_msvc` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_x86_64_gnu` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_x86_64_gnu` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_x86_64_gnullvm` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_x86_64_gnullvm` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `windows_x86_64_msvc` | `0.42.2` | MIT OR Apache-2.0 |
| cargo | `windows_x86_64_msvc` | `0.52.6` | MIT OR Apache-2.0 |
| cargo | `winreg` | `0.56.0` | MIT |
| cargo | `wit-bindgen` | `0.57.1` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| cargo | `yoke-derive` | `0.8.4` | Unicode-3.0 |
| cargo | `zbus_macros` | `5.19.0` | MIT |
| cargo | `zerocopy-derive` | `0.7.35` | BSD-2-Clause OR Apache-2.0 OR MIT |
| cargo | `zerocopy-derive` | `0.8.66` | BSD-2-Clause OR Apache-2.0 OR MIT |
| cargo | `zerofrom-derive` | `0.1.8` | Unicode-3.0 |
| cargo | `zeroize_derive` | `1.5.0` | Apache-2.0 OR MIT |
| cargo | `zerovec-derive` | `0.11.7` | Unicode-3.0 |
| cargo | `zvariant_derive` | `5.15.1` | MIT |
| npm | `@adobe/css-tools` | `4.5.0` | MIT |
| npm | `@babel/code-frame` | `7.29.20` | MIT |
| npm | `@babel/helper-validator-identifier` | `7.29.20` | MIT |
| npm | `@babel/runtime` | `7.29.20` | MIT |
| npm | `@emnapi/core` | `1.11.3` | MIT |
| npm | `@emnapi/runtime` | `1.11.3` | MIT |
| npm | `@emnapi/wasi-threads` | `1.2.3` | MIT |
| npm | `@exodus/bytes` | `1.16.0` | MIT |
| npm | `@jridgewell/gen-mapping` | `0.3.13` | MIT |
| npm | `@jridgewell/remapping` | `2.3.5` | MIT |
| npm | `@jridgewell/resolve-uri` | `3.1.3` | MIT |
| npm | `@jridgewell/sourcemap-codec` | `1.6.0` | MIT |
| npm | `@jridgewell/trace-mapping` | `0.3.31` | MIT |
| npm | `@napi-rs/wasm-runtime` | `1.2.2` | MIT |
| npm | `@oxc-project/types` | `0.163.0` | MIT |
| npm | `@rolldown/binding-android-arm-eabi` | `1.5.1` | MIT |
| npm | `@rolldown/binding-android-arm64` | `1.5.1` | MIT |
| npm | `@rolldown/binding-darwin-arm64` | `1.5.1` | MIT |
| npm | `@rolldown/binding-darwin-x64` | `1.5.1` | MIT |
| npm | `@rolldown/binding-freebsd-x64` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-arm-gnueabihf` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-arm64-gnu` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-arm64-musl` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-ppc64-gnu` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-s390x-gnu` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-x64-gnu` | `1.5.1` | MIT |
| npm | `@rolldown/binding-linux-x64-musl` | `1.5.1` | MIT |
| npm | `@rolldown/binding-openharmony-arm64` | `1.5.1` | MIT |
| npm | `@rolldown/binding-wasm32-wasi` | `1.5.1` | MIT |
| npm | `@rolldown/binding-win32-arm64-msvc` | `1.5.1` | MIT |
| npm | `@rolldown/binding-win32-x64-msvc` | `1.5.1` | MIT |
| npm | `@rolldown/pluginutils` | `1.1.2` | MIT |
| npm | `@tailwindcss/node` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-android-arm64` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-darwin-arm64` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-darwin-x64` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-freebsd-x64` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-linux-arm-gnueabihf` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-linux-arm64-gnu` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-linux-arm64-musl` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-linux-x64-gnu` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-linux-x64-musl` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-wasm32-wasi` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-win32-arm64-msvc` | `4.3.5` | MIT |
| npm | `@tailwindcss/oxide-win32-x64-msvc` | `4.3.5` | MIT |
| npm | `@tailwindcss/vite` | `4.3.5` | MIT |
| npm | `@tauri-apps/cli` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-darwin-arm64` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-darwin-x64` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-linux-arm-gnueabihf` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-linux-arm64-gnu` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-linux-arm64-musl` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-linux-riscv64-gnu` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-linux-x64-gnu` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-linux-x64-musl` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-win32-arm64-msvc` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-win32-ia32-msvc` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@tauri-apps/cli-win32-x64-msvc` | `2.13.1` | Apache-2.0 OR MIT |
| npm | `@testing-library/dom` | `10.4.2` | MIT |
| npm | `@testing-library/jest-dom` | `8.0.0` | MIT |
| npm | `@testing-library/react` | `16.3.3` | MIT |
| npm | `@testing-library/user-event` | `14.6.15` | MIT |
| npm | `@tybys/wasm-util` | `0.10.3` | MIT |
| npm | `@types/aria-query` | `5.0.4` | MIT |
| npm | `@types/chai` | `5.2.3` | MIT |
| npm | `@types/deep-eql` | `4.0.2` | MIT |
| npm | `@types/estree` | `1.0.11` | MIT |
| npm | `@types/react` | `19.3.4` | MIT |
| npm | `@types/react-dom` | `19.3.0` | MIT |
| npm | `@typescript/typescript-aix-ppc64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-android-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-darwin-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-darwin-x64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-freebsd-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-freebsd-x64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-arm` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-loong64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-mips64el` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-ppc64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-riscv64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-s390x` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-linux-x64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-netbsd-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-netbsd-x64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-openbsd-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-openbsd-x64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-sunos-x64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-win32-arm64` | `7.1.2` | Apache-2.0 |
| npm | `@typescript/typescript-win32-x64` | `7.1.2` | Apache-2.0 |
| npm | `@vitejs/plugin-react` | `6.3.1` | MIT |
| npm | `@vitest/mocker` | `5.1.2` | MIT |
| npm | `@vitest/spy` | `5.1.2` | MIT |
| npm | `ansi-regex` | `5.0.1` | MIT |
| npm | `ansi-styles` | `5.2.0` | MIT |
| npm | `aria-query` | `5.3.0` | Apache-2.0 |
| npm | `assertion-error` | `2.0.1` | MIT |
| npm | `bcp-47` | `3.0.1` | MIT |
| npm | `bcp-47-match` | `3.0.0` | MIT |
| npm | `chai` | `6.3.0` | MIT |
| npm | `character-entities` | `2.0.2` | MIT |
| npm | `css.escape` | `1.5.1` | MIT |
| npm | `csstype` | `3.2.4` | MIT |
| npm | `data-urls` | `8.0.0` | MIT |
| npm | `decimal.js` | `10.6.0` | MIT |
| npm | `dequal` | `2.0.3` | MIT |
| npm | `detect-libc` | `2.1.2` | Apache-2.0 |
| npm | `dom-accessibility-api` | `0.5.16` | MIT |
| npm | `dom-accessibility-api` | `0.6.3` | MIT |
| npm | `enhanced-resolve` | `5.27.3` | MIT |
| npm | `entities` | `9.0.0` | BSD-2-Clause |
| npm | `es-module-lexer` | `2.3.2` | MIT |
| npm | `estree-walker` | `3.0.3` | MIT |
| npm | `expect-type` | `1.4.0` | Apache-2.0 |
| npm | `fdir` | `6.5.0` | MIT |
| npm | `fsevents` | `2.3.3` | MIT |
| npm | `graceful-fs` | `4.2.12` | BlueOak-1.0.0 |
| npm | `html-encoding-sniffer` | `7.0.0` | MIT |
| npm | `indent-string` | `4.0.0` | MIT |
| npm | `is-alphabetical` | `2.0.1` | MIT |
| npm | `is-alphanumerical` | `2.0.1` | MIT |
| npm | `is-decimal` | `2.0.1` | MIT |
| npm | `is-potential-custom-element-name` | `1.0.1` | MIT |
| npm | `jiti` | `2.7.0` | MIT |
| npm | `js-tokens` | `4.0.0` | MIT |
| npm | `jsdom` | `31.3.0` | MIT |
| npm | `lightningcss` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-android-arm64` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-darwin-arm64` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-darwin-x64` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-freebsd-x64` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-linux-arm-gnueabihf` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-linux-arm64-gnu` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-linux-arm64-musl` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-linux-x64-gnu` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-linux-x64-musl` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-win32-arm64-msvc` | `1.33.0` | MPL-2.0 |
| npm | `lightningcss-win32-x64-msvc` | `1.33.0` | MPL-2.0 |
| npm | `lru-cache` | `11.6.3` | BlueOak-1.0.0 |
| npm | `lz-string` | `1.5.0` | MIT |
| npm | `magic-string` | `1.5.1` | MIT |
| npm | `min-indent` | `1.0.1` | MIT |
| npm | `nanoid` | `3.3.20` | MIT |
| npm | `napi-windows-process-start-time` | `0.1.0` | MIT |
| npm | `obug` | `3.0.0` | MIT |
| npm | `parse5` | `8.1.1` | MIT |
| npm | `parse5-parser-stream` | `8.1.1` | MIT |
| npm | `picocolors` | `1.1.1` | ISC |
| npm | `picomatch` | `4.0.7` | MIT |
| npm | `postcss` | `8.5.35` | MIT |
| npm | `pretty-format` | `27.5.1` | MIT |
| npm | `punycode` | `2.3.1` | MIT |
| npm | `react-is` | `17.0.2` | MIT |
| npm | `redent` | `3.0.0` | MIT |
| npm | `rolldown` | `1.5.1` | MIT |
| npm | `saxes` | `6.0.0` | ISC |
| npm | `source-map-js` | `1.3.0` | BSD-3-Clause |
| npm | `std-env` | `4.3.0` | MIT |
| npm | `strip-indent` | `3.0.0` | MIT |
| npm | `tailwindcss` | `4.3.5` | MIT |
| npm | `tapable` | `2.3.6` | MIT |
| npm | `tinybench` | `6.2.5` | MIT |
| npm | `tinyexec` | `1.6.0` | MIT |
| npm | `tinyglobby` | `0.2.17` | MIT |
| npm | `tldts` | `7.6.9` | MIT |
| npm | `tldts-core` | `7.6.9` | MIT |
| npm | `tough-cookie` | `6.1.1` | BSD-3-Clause |
| npm | `tr46` | `7.0.0` | MIT |
| npm | `tslib` | `2.8.1` | 0BSD |
| npm | `typescript` | `7.1.2` | Apache-2.0 |
| npm | `undici` | `8.14.1` | MIT |
| npm | `vite` | `8.4.4` | MIT |
| npm | `vitest` | `5.1.2` | MIT |
| npm | `w3c-xmlserializer` | `6.0.0` | MIT |
| npm | `webidl-conversions` | `8.0.1` | BSD-2-Clause |
| npm | `whatwg-mimetype` | `5.0.0` | MIT |
| npm | `whatwg-url` | `17.3.2` | MIT |
| npm | `why-is-node-running` | `3.2.1` | MIT |
| npm | `xml-name-validator` | `5.0.0` | Apache-2.0 |
| npm | `xmlchars` | `2.2.0` | MIT |
| build-tool | `meson` | `1.12.1` | Apache-2.0 |
| build-tool | `ninja` | `1.13.2` | Apache-2.0 |

</details>

## 5. Sistem Tarafından Sağlanan Kütüphaneler (Paketle Dağıtılmaz)

| Kütüphane | Sürüm / Koşul | Lisans | Not |
|---|---|---|---|
| `glibc (libc.so.6 / libm.so.6)` | `>= 2.35` | LGPL-2.1-or-later | OS runtime (not bundled) |
| `libwebkit2gtk-4.1 / libjavascriptcoregtk-4.1` | `4.1` | LGPL-2.1-or-later / BSD-2-Clause | OS runtime (not bundled) |
| `libgtk-3 / libgdk-3 / libgdk_pixbuf-2.0` | `3.x` | LGPL-2.1-or-later | OS runtime (not bundled) |
| `libcairo / libglib-2.0 / libgobject-2.0 / libgio-2.0` | `system` | LGPL-2.1-or-later / MPL-1.1 | OS runtime (not bundled) |
| `libsoup-3.0` | `3.0` | LGPL-2.0-or-later | OS runtime (not bundled) |
| `libdbus-1` | `1.x` | AFL-2.1 OR GPL-2.0-or-later | OS runtime (not bundled) |
| `libgcc_s` | `system` | GPL-3.0-or-later WITH GCC-exception-3.1 | OS runtime (not bundled) |
