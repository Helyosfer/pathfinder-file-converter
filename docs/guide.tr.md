# Pathfinder teknik kılavuzu

[Ana sayfa](../README.tr.md) · [English](guide.md)

## Neden Pathfinder?

- **Tasarım gereği %100 yerel ve çevrimdışı:** Pathfinder hiçbir koşulda kendiliğinden ağa çıkmaz. Telemetri, çökme raporu gönderici, arka planda güncelleme denetimi veya çalışma alanında HTTP istemci kütüphanesi yoktur. *Ayarlar → Hakkında ve destek* düğmeleri yalnızca siz tıkladığınızda sistem tarayıcınızı açar.
- **Dönüştürücüler paketle gelir:** Tüm çözücüler ve kodlayıcılar (`pathfinder`, `pf-ffmpeg` ve `libmp3lame.so.0`) paketin içindedir. Kullanıcının ayrıca FFmpeg, ImageMagick veya LAME kurması gerekmez.
- **Süreç yalıtımı ve kaynak güvenliği:** Her dönüşüm ayrı bir işçi süreçte (`--pf-worker`) çalışır; donma zaman aşımı ve çökme/iptal temizliği bulunur. Kaynak dosya asla değiştirilmez, mevcut çıktıların üzerine yazılmaz ve yarım geçici dosyalar temizlenir.
- **Çift dilli arayüz:** Türkçe ve İngilizce (`tr` / `en`) anlık dil geçişi ve kalıcı ayarlar.


## Güncel Platform Desteği

| Platform | Durum | Notlar |
|---|---|---|
| **Linux (`x86_64`)** | **Birincil hedef (v0.1.0 ön sürüm)** | Tauri 2 + WebKitGTK (`libwebkit2gtk-4.1`), Ubuntu 22.04 (`glibc >= 2.35`) tabanlı derleme. Planlanan paketler: `.tar.gz`, `AppImage` ve `.deb`. |
| **Windows (`x86_64`)** | Planlandı (v0.1 sonrası) | v0.1.0 paketinde yer almaz. İlk Windows sürümleri kod imzasız olacaktır. |
| **macOS** | Henüz planlanmadı | Windows sonrasında değerlendirilecektir. |

## Desteklenen Biçimler ve Özellikler

### Dönüşüm Tablosu

| Kategori | Giriş Biçimleri | Çıkış Biçimleri | Küçültme / Özel Yetenekler |
|---|---|---|---|
| **Görseller** | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/HEIF (8/10/12 bit), JPEG XL (JXL) | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, PDF | Hedef dosya boyutuna küçültme ("en çok N MB"), saydamlık koruması, ICC/nclx → sRGB, PQ/HLG HDR → SDR ton eşleme |
| **Vektör** | SVG | PNG, JPEG, WebP, ICO, PDF (vektör) | Çözünürlüğe uygun rasterleştirme ve vektör PDF çıktısı |
| **PDF** | PDF | PNG, JPEG, WebP (sayfa sayfa klasör) | Taranmış PDF boyut küçültme (`120 dpi` tabanı; seçilebilir/OCR metin, vektör ve yer imleri korunur; dijital imzalı ve şifreli PDF'ler bozulmaması için reddedilir) |
| **Ses** | MP3, WAV, FLAC, OGG (Vorbis/Opus), M4A/AAC, WhatsApp Opus ses kayıtları | MP3, WAV, FLAC, OGG, M4A | Etiket ve kapak resmi aktarımı; dinamik yüklenen LAME 4.1 ile VBR `-V 2`, Xing/Info boşluksuz kare ve ID3v2.3 |
| **Video** | MP4, MOV, MKV, WebM, AVI | MP4 (H.264), MOV, MKV, WebM (VP9+Opus), AVI, GIF, MP3, WAV, M4A, FLAC, OGG | Uyumlu akışlarda kayıpsız akış kopyası; H.264'te isteğe bağlı GPU hızlandırma; HDR (PQ/HLG, Dolby Vision 8.x/7 taban katmanı) → SDR BT.709 ton eşleme |
| **Ofis** | — | — | V2 yol haritasına ertelendi (v0.1'de DOCX/XLSX/PPTX dönüştürülmez) |

### Koşullu Özellikler ve Bilinen Sınırlar

- **Akış kopyası ve yeniden kodlama:** MP4/MOV/MKV arasında uyumlu H.264/HEVC akışları mümkünse kayıpsız yeniden paketlenir; uyumsuz kodlayıcılar (ör. MPEG-4 Part 2 veya SDR ton eşleme gereken HDR) yeniden kodlanır.
- **GPU video hızlandırma (H.264):** *Ayarlar → Performans → Ekran kartıyla hızlandır (video)* altından `Otomatik` / `Açık` / `Kapalı` seçilebilir. Linux'ta donanım kodlayıcıları **`NVENC → VAAPI → Vulkan → CPU`** sırasıyla sınanır, yazılım Vulkan aygıtları dışlanır, aynı anda en çok bir GPU kodlama yuvası kullanılır (toplu kuyruktaki diğer işler CPU'da paralel ilerler) ve sürücü yoksa ya da işlem ortasında donanım hatası oluşursa uygulama sessizce CPU'ya (`libopenh264`) döner. WebM (VP9), AVI ve GIF her zaman CPU ile kodlanır.
- **HDR ve renk:** 10 bit PQ/HLG görsel ve videolar SDR BT.709 / sRGB'ye ton eşlenir. SDR/HDR10 taban katmanı bulunmayan Dolby Vision Profil 5 desteklenmez.
- **PDF küçültme:** Yalnızca taranmış sayfa görsellerini yeniden sıkıştırır (`120 dpi` alt sınır, kalite eşiği `>= 50`). İstenen bayt sınırına inemeyen belgeler kaynağı bozmadan `cannotReach` iletisi döner. İmzalı (`signed`) ve şifreli (`encrypted`) PDF'ler bilerek reddedilir.
- **En küçük pencere boyutu:** `520 × 420` CSS piksel (`tauri.conf.json`).
- **İmzasız paketler ve doğrulama:** v0.1.0 Linux paketleri kod imzalı veya PGP imzalı **değildir**. `SHA256SUMS.txt` dosyası yalnızca dosya bütünlüğünü (bozulmaya karşı) doğrular, yayıncı kimliği kanıtlamaz. İmzalı dağıtım (GitHub Artifact Attestations / Cosign veya sürüm PGP imzası) sonraki sürümler için planlanmıştır.

## Kurulum (Linux `x86_64`, `glibc >= 2.35`)

> **Yayın durumu:** Ön sürüm (`v0.1.0` yayın adayı). Hazır paketler henüz yayımlanmamıştır; ilk GitHub sürümü yayımlanana kadar aşağıdaki "Kaynaktan Derleme" adımlarını kullanabilirsiniz. Aşağıdaki kurulum adımları `v0.1.0` paketleri yayımlandığında geçerli olacaktır.

### Paketlenen Bileşenler ve Sistem Bağımlılıkları

- **Her paketin içinde gelir:** `pathfinder`, `pf-ffmpeg`, `libmp3lame.so.0`, toplanan lisans ve telif bildirimleri (`licenses/app/`, `licenses/ffmpeg/`, `licenses/lame/` ve AppImage'da `licenses/appimage/`), `THIRD_PARTY_LICENSES.md` ve `SOURCE-OFFER.txt`.
- **İşletim sisteminizden beklenir (paketlenmez):** `glibc >= 2.35`, `libgtk-3`, `libwebkit2gtk-4.1` ve standart masaüstü kütüphaneleri (çoğu GTK masaüstünde hazırdır; `.deb` paketinde otomatik çözülür). Doğrudan `AppImage` bağlama için ayrıca FUSE 3 (`/dev/fuse` + `fusermount3`) gerekir; FUSE olmayan ortamlarda `--appimage-extract-and-run` kullanılır.

### 1. Bütünlük Doğrulaması (`SHA-256`)

Yayın sayfasında yayımlandığında seçtiğiniz paketi ve `SHA256SUMS.txt` dosyasını indirip dosya bütünlüğünü doğrulayın:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```

> Not: `SHA256SUMS.txt` bozulmaya karşı bütünlük doğrulaması sağlar; v0.1.0 paketleri imzasızdır.

### 2. Debian / Ubuntu (`.deb`)

```sh
# Kurulum (Ubuntu 22.04+, Debian 12+)
sudo apt update
sudo apt install ./pathfinder_0.1.0_amd64.deb

# Uygulama menüsünden veya uçbirimden başlatma
pathfinder

# Güncelleme: 0.1.1 yerine yeni sürüm numarasını yazın
sudo apt install ./pathfinder_0.1.1_amd64.deb

# Kaldırma (~/.local/share/pathfinder altındaki kullanıcı ayarları korunur)
sudo apt remove pathfinder
```

### 3. AppImage (`.AppImage`)

Doğrudan çalıştırma için FUSE 3 (`/dev/fuse` + `fusermount3`) gerekir; FUSE olmayan ortamlarda `--appimage-extract-and-run` ile çalışır:

```sh
chmod +x pathfinder-0.1.0-linux-x86_64.AppImage

# Doğrudan çalıştırma (FUSE)
./pathfinder-0.1.0-linux-x86_64.AppImage

# FUSE olmayan ortamlarda (ör. konteyner)
./pathfinder-0.1.0-linux-x86_64.AppImage --appimage-extract-and-run
```

Güncellemek için yeni `.AppImage` dosyasını koymanız, kaldırmak için dosyayı silmeniz yeterlidir.

### 4. Taşınabilir Arşiv (`.tar.gz`)

```sh
tar -xzf pathfinder-0.1.0-linux-x86_64.tar.gz
./pathfinder-0.1.0-linux-x86_64/pathfinder
```

`pathfinder`, `pf-ffmpeg` ve `libmp3lame.so.0` aynı klasörde kalmalıdır. Kaldırmak için açılan klasörü silebilirsiniz.

<a id="build"></a>

## Kaynaktan Derleme (Linux `x86_64`)

### Ön Koşullar (Yalnızca Derleme Makinesinde)

- Rust `stable` (`rustfmt` ve `clippy` bileşenleriyle)
- Node.js `22+` ve `npm`
- Python 3
- C/C++ araç takımı (`gcc`, `g++`, `make`), `pkg-config`, `nasm`, `cmake`, `bzip2`, `xz`, `gpgv`, `curl`
- Tauri 2 / WebKitGTK geliştirme başlıkları:
  - **Ubuntu / Debian:** `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev`
  - **Arch / CachyOS:** `webkit2gtk-4.1 gtk3 libayatana-appindicator librsvg openssl nasm cmake`
- Paketleme için (`scripts/package-linux.sh`): `squashfs-tools`, `desktop-file-utils`, `dpkg-dev`

### Uygulamayı çalıştırma

Yukarıdaki araçları kurduktan sonra terminalde aşağıdaki komutları çalıştırın. İlk derleme bağımlılıkları indirir ve biraz zaman alabilir.

```sh
git clone https://github.com/Helyosfer/pathfinder-file-converter.git
cd pathfinder-file-converter
npm ci
npm run app
./target/debug/pathfinder
```

### Derleme, Test ve Paketleme

```sh
npm ci

# Tam denetim: lisans güncelliği, rustfmt, clippy (-D warnings),
# pf-ffmpeg & libmp3lame derleme, Rust testleri, Vitest, tsc ve vite
scripts/check.sh

# Donanım GPU testleriyle (NVENC/VAAPI/Vulkan bulunan sistemde)
PF_TEST_GPU=1 scripts/check.sh

# Hata ayıklama uygulaması (target/debug/pathfinder)
npm run app

# Yayın derlemesi (target/release/pathfinder)
npm run release

# .tar.gz, AppImage, .deb, lisans, karşılık kaynak arşivi ve SHA256SUMS.txt üretimi
scripts/package-linux.sh --max-glibc 2.35

# Üretilen paketleri ve negatif güvenlik testlerini doğrulama
python3 scripts/verify-linux-packages.py --dir dist-linux --max-glibc 2.35 --self-test-negative
```

> **Not:** Düz `cargo build --release`, güncel ön yüz paketlenmeden yayın ikilisi üretilmesini engellemek için `src-tauri/build.rs` tarafından bilerek durdurulur; her zaman `npm run release` kullanın.

## Mimari Özeti

```text
crates/pf-core/       İçerik baytlarından biçim tanıma, dönüşüm tablosu, sıralama, çıktı adları
crates/pf-convert/    Görsel (raster/HEIC/AVIF/JXL/SVG/renk), PDF okuma/yazma/küçültme, Ses (symphonia/FLAC/Vorbis/WAV/LAME dlopen), Video (pf-ffmpeg + GPU)
crates/pf-store/      Kalıcı ayarlar, profiller ve kullanım sıklığına göre hedef sıralaması
src-tauri/            Tauri 2 komutları, işçi denetleyicisi (--pf-worker), eşzamanlılık sınırı, sistem taraması, destek bağlantı izin listesi
src/                  React 19 + TypeScript + Tailwind v4 arayüzü (tr, en)
scripts/              Tekrarlanabilir pf-ffmpeg & LAME 4.1 derlemeleri, lisans üretici, check.sh, Linux paketleyici
```

- **Bağımlılık ve lisans güncelliği:** `Cargo.lock` veya `package-lock.json` değiştiğinde `python3 scripts/gen-licenses.py --write` çalıştırın; bayat `THIRD_PARTY_LICENSES.md` yerel kontrolde reddedilir.
- **Performans ölçümü:** Büyük geçici videoları SSD aşınmasını önlemek için RAM üzerinde (`tmpfs`, ör. `/dev/shm/pf/`) tutun; ısınma + tekrarlı ölçüm alın ve işçi RSS, `pf-ffmpeg` RSS, eşzamanlı toplam bellek ile VRAM'i ayrı raporlayın.

## Güvenlik ve Gizlilik

- Çevrimdışı sözleşme: `default-src 'self'`, `connect-src ipc: http://ipc.localhost`, çalışma alanında sıfır HTTP istemci paketi ve WebView'de serbest `opener:allow-open-url` izni yok.
- `pf-ffmpeg`, `--disable-network` ve yalnızca `file` / `pipe` protokolleriyle derlenir.
- Güvenlik açıklarını özel olarak bildirmek için [SECURITY.md](../SECURITY.md) dosyasına bakın.

## Katkı ve Yol Haritası

- Katkılar memnuniyetle karşılanır: [CONTRIBUTING.md](../CONTRIBUTING.md) ve [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md).
- Sürüm geçmişi için [CHANGELOG.md](../CHANGELOG.md), sonraki sürümler için [ROADMAP.md](../ROADMAP.md) (Windows `x86_64`, Flatpak/AUR/winget, Ofis V2).

## Lisanslama

- **Pathfinder kaynak kodu:** **MIT** ([LICENSE-MIT](../LICENSE-MIT)) veya **Apache-2.0** ([LICENSE-APACHE](../LICENSE-APACHE)) altında çift lisanslıdır.
- **Ana `pathfinder` ikilisi:** Statik bağlı GPL/AGPL veya LGPL bağımlılık içermez. Statik bağlı Rust paketleri (Linux çalışma zamanındaki 21 `MPL-2.0` paketi dahil) ve gömülü arayüz bileşenleri (React, React DOM, `OFL-1.1` altında IBM Plex Sans, i18next, Tauri paketleri) `licenses/app/INDEX.md` içinde listelenir. Yalnızca SPDX bilgisi bulunan kayıtlar ikili dağıtım öncesinde ayrıca incelenmelidir.
- **Paketlenen yan ikili, paylaşımlı kütüphane ve AppImage çalışma zamanı:**
  - `pf-ffmpeg` (ayrı süreç yan ikilisi): yamasız FFmpeg 9.1 (**LGPL-2.1-or-later**, `--enable-gpl`/`--enable-nonfree` yok) ve BSD/MIT/Zlib kodlayıcılarıyla derlenir. Ayrıntılar: [docs/ffmpeg.md](../docs/ffmpeg.md) ve paket içindeki `licenses/ffmpeg/buildconf.txt`. Not: OpenH264 kaynak kodu **BSD-2-Clause** lisanslıdır; ancak Cisco'nun H.264 patent kapsamı yalnızca Cisco tarafından dağıtılan hazır ikililer için geçerlidir, kaynaktan derlenen statik ikili bu kapsamı devralmaz. İkili dağıtımında H.264 patent değerlendirmesi ayrıca yapılmalıdır.
  - `libmp3lame.so.0` (`dlopen` ile yüklenen paylaşımlı kütüphane): yamasız LAME 4.1 (**LGPL-2.0-or-later**); kullanıcı uyumlu bir derlemeyle değiştirebilir.
  - `AppImage` çalışma zamanı: AppImage `type2-runtime` 20251108 (**MIT**, `Copyright (c) 2004-23 probonopd`) ve içine statik bağlı `libfuse 3.15.0` (**LGPL-2.1-only**), `squashfuse 0.5.2` (`BSD-2-Clause`), `musl 1.2.5` (`MIT`), `zstd` (`BSD-3-Clause`), `zlib 1.4` (`Zlib`) ve `mimalloc` (`MIT`). Tüm özgün bildirimler `licenses/appimage/` altında yer alır.
- **Karşılık gelen kaynaklar ve çevrimdışı yeniden derleme:** İkili paketlere eşlik eden `pathfinder-0.1.0-corresponding-source.tar.gz` arşivi; FFmpeg 9.1, LAME 4.1 ve kodlayıcı kaynak arşivlerini (GPG imzalarıyla), AppImage `type2-runtime` + `libfuse 3.15.0` + `squashfuse 0.5.2` kaynaklarını ve Linux çalışma zamanındaki 21 `MPL-2.0` `.crate` arşivini içerir. FFmpeg ve LAME `PF_OFFLINE=1` ile çevrimdışı derlenebilir. AppImage çalışma zamanının özgün derleme tarifi ağ erişimi gerektirir.
- 7 sınıflı tam bağımlılık envanteri: [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).
