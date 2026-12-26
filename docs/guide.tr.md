# Pathfinder teknik kılavuzu

[Ana sayfa](../README.md) · [Resimli tur](tour.tr.md) · [English](guide.md)

## Neden Pathfinder?

- **Tasarım gereği yerel:** Dosyalarınız bilgisayarınızda kalır. Dönüşümler yerel olarak yapılır. Telemetri, çökme raporu gönderici ve arka planda güncelleme denetimi yoktur. İsteğe bağlı video bileşenleri yalnızca sizin isteğiniz üzerine resmi sağlayıcıdan indirilir. *Ayarlar → Hakkında ve destek* düğmeleri yalnızca siz tıkladığınızda tarayıcınızı açar.
- **Dönüştürücüler paketle gelir:** Dönüştürücüler (`pathfinder`, `pf-ffmpeg` ve `libmp3lame.so.0`) paketin içindedir. Ayrıca FFmpeg, ImageMagick, LAME ya da bir ofis programı kurmanız gerekmez. Linux'ta bazı MP4, MOV ve MKV dönüşümleri Cisco'nun ücretsiz OpenH264 bileşenini ister; onu *Ayarlar*'dan indirebilirsiniz. Windows'ta gerekmez.
- **Süreç yalıtımı ve kaynak güvenliği:** Her dönüşüm ayrı bir işçi süreçte (`--pf-worker`) çalışır; donma zaman aşımı, bellek sınırı (bilgisayarın belleğinin dörtte üçü, en az 3 GB; Linux'ta ekran kartıyla kodlanan videoyu kapsamaz) ve çökme/iptal temizliği bulunur. Kaynak dosya asla değiştirilmez, mevcut çıktıların üzerine yazılmaz ve yarım geçici dosyalar temizlenir.
- **Çift dilli arayüz:** Türkçe ve İngilizce (`tr` / `en`) anlık dil geçişi ve kalıcı ayarlar.


## Güncel Platform Desteği

| Platform | Durum | Notlar |
|---|---|---|
| **Linux (`x86_64`)** | **Destekleniyor (v0.2.1)** | Tauri 2 + WebKitGTK (`libwebkit2gtk-4.1`), Ubuntu 22.04 (`glibc >= 2.35`) tabanlı derleme. Paketler: `.tar.gz`, `AppImage` ve `.deb`. |
| **Windows (`x86_64`)** | Önizleme (v0.2.1) | İmzasız kurulum programı ve kurulumsuz ZIP. NVIDIA kartlı Windows 11'de denendi; bkz. [Windows önizlemesi](#windows). |
| **macOS** | Henüz planlanmadı | Katkılara açık. |

## Desteklenen Biçimler ve Özellikler

### Dönüşüm Tablosu

| Kategori | Giriş Biçimleri | Çıkış Biçimleri | Küçültme / Özel Yetenekler |
|---|---|---|---|
| **Görseller** | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC/HEIF (8/10/12 bit), JPEG XL (JXL) | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, PDF | Hedef dosya boyutuna küçültme ("en çok N MB"), saydamlık koruması, ICC/nclx → sRGB, PQ/HLG HDR → SDR ton eşleme; hareketli GIF küçültmede ve WebP'de hareketli kalır (çok uzun ya da büyük olanın WebP'si tek karedir, sonuç bunu söyler); çok sayfalı TIFF bütün sayfalarıyla (tek PDF ya da resim klasörü). ICO yalnız PNG, JPEG, WebP, BMP ve GIF olur; HEIC'ten ICO yapılmaz |
| **Vektör** | SVG | PNG, JPEG, WebP, ICO, PDF (vektör) | Çözünürlüğe uygun rasterleştirme ve vektör PDF çıktısı |
| **PDF** | PDF | PNG, JPEG, WebP (sayfa sayfa klasör), PDF (birleştirme, sıralama, döndürme, sayfa silme ve ayırma) | Taranmış PDF boyut küçültme (`120 dpi` tabanı; seçilebilir/OCR metin, vektör ve yer imleri korunur; dijital imzalı ve şifreli PDF'ler bozulmaması için reddedilir) |
| **Ses** | MP3, WAV, FLAC, OGG (Vorbis/Opus), M4A/AAC, WhatsApp Opus ses kayıtları | MP3, WAV, FLAC, OGG, M4A | Etiket ve kapak resmi yalnızca *Konum ve cihaz bilgilerini çıktıya aktar* açıkken (gelişmiş mod) aktarılır; WAV'a hiçbir etiket, M4A'ya kapak yazılmaz; dinamik yüklenen LAME 4.1 ile VBR `-V 2`, Xing/Info boşluksuz kare ve ID3v2.3 |
| **Video** | MP4, MOV, MKV, WebM, AVI, TS (MPEG-TS; `.ts`, `.mts`, `.m2ts`, `.m2t`) | MP4 (H.264), MOV, MKV, WebM (VP9+Opus), AVI, GIF, MP3, WAV, M4A, FLAC, OGG | Uyumlu akışlarda kayıpsız akış kopyası; metin altyazılar MP4, MOV, MKV ve WebM'ye taşınır; H.264'te isteğe bağlı GPU hızlandırma; HDR (PQ/HLG, Dolby Vision 8.x/7 taban katmanı) → SDR BT.709 ton eşleme |
| **Belgeler** | DOCX, XLSX, PPTX, ODT, ODS (şablonları ve makrolu olanları da) | PDF; DOCX ve ODT ayrıca EPUB | Programın kendi dönüştürücüsü; aktarılamayan ya da değiştirilen şeyler listelenir; e-kitapta ad, yazar, dil, kapak ve bölümler |
| **Altyazı** | SRT, WebVTT, ASS/SSA, süreleri yazılı düz metin (YouTube dökümü, şarkı sözü) | SRT, WebVTT, ASS, düz metin | Çıktı hep UTF-8; eski kodlamalar (Windows-1254 gibi) tanınır, bozulmuş Türkçe harfler onarılır; YouTube'un yinelenen satırları ve ASS'nin kare kare tabelaları birleştirilir |

### Koşullu Özellikler ve Bilinen Sınırlar

- **Akış kopyası ve yeniden kodlama:** MP4, MOV, MKV ve TS kaynaklarındaki uyumlu H.264/HEVC akışları MP4, MOV ya da MKV'ye mümkünse kayıpsız yeniden paketlenir; uyumsuz akışlar (ör. MP4'e giden MPEG-4 Part 2) yeniden kodlanır. MP4, MOV ya da MKV'ye uymayan ses AAC'ye (en çok stereo) çevrilir; WebM'de Opus, AVI'de AC-3 kullanılır.
- **TS ve TV kayıtları:** Birden çok kanal içeren kayıttan görüntüsü en büyük olan alınır. İndirilen filmin başına ya da içine ayrı bir akış olarak eklenmiş bölüm (çoğunlukla reklam) varsa yalnız film alınır; filmin kendi akışına yazılmış reklam sonuçta kalır. Dışarıda kalanlar sonucun yanında belirtilir: öteki kanallar, bu bölümler, okunamayan ses, teletekst ve yeni dosyaya sığmayan resim altyazılar. Taramalı (interlaced) görüntü yeniden kodlanırken tam kareye çevrilir, kopyalanırken olduğu gibi kalır. Şifreli yayınlar ile AC-4 sesi ve AVS görüntüsü çözülemez.
- **Büyük dosyalar:** Kaynak ya da çıktı yaklaşık 256 MB'tan büyükse MP4 ve MOV'da dizin dosyanın sonunda kalır; böylece dosya diske bir kez yazılır. Oynatıcılar bu dizini de okur.
- **GPU video hızlandırma (H.264):** *Ayarlar → Performans → Ekran kartıyla hızlandır (video)* altından `Otomatik` / `Açık` / `Kapalı` seçilebilir. Linux'ta donanım kodlayıcıları **`NVENC → VAAPI → Vulkan → CPU`** sırasıyla sınanır, yazılım Vulkan aygıtları dışlanır, ekran kartında aynı anda tek video kodlanır. Cisco'nun OpenH264 bileşeni kuruluysa öteki videolar CPU'da paralel ilerler; kurulu değilse ekran kartını bekler ve kendiliğinden başlar. `Otomatik`, ağır videolarda, işlemci yavaşsa ya da bileşen kurulu değilse ekran kartını kullanır. Sürücü yoksa, işlem ortasında donanım hatası oluşursa ya da kart 45 saniye içinde ilk kareyi vermezse uygulama CPU kodlayıcısına (kuruluysa Cisco'nun OpenH264 bileşeni) döner. WebM (VP9), AVI ve GIF her zaman CPU ile kodlanır.
- **Belgeler:** Dönüştürücü sayfaları kendisi dizer. Calibri, Cambria, Arial, Times New Roman ve Courier New yerine harfleri aynı genişlikte olan yazı tipleri (Carlito, Caladea, Liberation) kullanılır. Öteki yazı tipleri, bilgisayarda kurulu olsalar da benzeriyle yazılır ve bu belirtilir. Paketteki yazı tiplerinde bulunmayan harfler (ör. Çince, emoji) bilgisayarın yazı tiplerinden alınır.
- **Belgelerde desteklenmeyenler:** eski ikili biçimler (`.doc`, `.xls`, `.ppt`), parolalı dosyalar ve makrolar (yok sayılır). Belgenin bağlantı verdiği dış resimler indirilmez. Gömülü nesnelerin yalnız dosyada saklanan resmi görünür. Excel ve ODS'de hesaplama yapılmaz: hücrelerde programın kaydettiği son değerler yazılır. Excel'de biçimi bilgisayara bırakılmış tarih, sayı ve para birimleri bilgisayarın bölge ayarına göre, Windows'un o bölge için hazır düzeninde yazılır (364 bölge; listede olmayan bölgede uluslararası İngilizce düzen; Windows'ta elle değiştirilmiş biçimler okunmaz). Kâğıt boyunu yazmayan Excel ve ODS dosyaları bölgeye göre A4 ya da Letter çıkar. Word ve PowerPoint'teki grafiklerin sayıları belgenin dilinde yazılır.
- **Sayfa sayısı ölçümü (0.2.0):** Word'ün sayfa sayısını içine yazdığı, herkese açık, 2 ile 44 sayfa arasındaki 637 belgenin 586'sında sayfa sayısı aynı çıktı; 40'ında bir sayfa, 11'inde daha çok fark vardı. Belgelerin bir bölümü geliştirme sırasında da kullanıldı.
- **E-kitap:** EPUB 3. Bölümler başlıklardan ya da "Bölüm 1" gibi satırlardan bulunur; e-kitap ayarlarında bunun yerine elle konmuş sayfa sonları da seçilebilir. Word'den yapılan kitaplar EPUBCheck ile denetlendi.
- **Altyazı:** Dosya eski bir kodlamadaysa aynı biçimi UTF-8 olarak yeniden yazan bir düğme çıkar. Önceden yanlış kaydedilmiş Türkçe harfler de (`þarký`, `ÅŸarkÄ±`) düzelir. Birden çok yazı biçimi ya da elle yerleştirilmiş yazı kullanan ASS dosyasında kaybolan görünüş ve süresi yazılmamış satırlar sonucun yanında belirtilir; tek biçimli dosyanın yazı tipi ve rengi not düşülmeden kalkar. Şarkı sözü dosyasının (`.lrc`) uzantısını önce `.txt` yapın. Videonun içindeki altyazı ayrı bir dosyaya çıkarılmaz.
- **PDF sayfaları:** Yer imleri, bağlantılar ve form alanı değerleri korunur. İmzalı bir PDF'in imzası yeni dosyada geçerli olmaz; bu, kaydetmeden önce söylenir. Şifreli PDF'ler düzenlenmez.
- **Videodan GIF:** Yalnız ilk 30 saniye alınır; saniyede en çok 15 kare, uzun kenar en çok 640 pikseldir.
- **HDR ve renk:** 10 bit PQ/HLG görseller ve yeniden kodlanan HDR videolar SDR BT.709 / sRGB'ye ton eşlenir. MP4, MOV ya da MKV'ye yeniden kodlanmadan taşınan video HDR kalır. SDR/HDR10 taban katmanı bulunmayan Dolby Vision Profil 5 desteklenmez.
- **CPU ile H.264 (Linux):** Ekran kartı olmadan H.264 kodlamak için Cisco'nun OpenH264 bileşeni gerekir. Pakette yoktur; *Ayarlar → İsteğe bağlı bileşenler* altından Cisco'dan indirebilirsiniz (yaklaşık 0,6 MB, bir kez). İstediğiniz zaman kapatabilir ya da kaldırabilirsiniz. Akış kopyası, WebM, GIF, AVI, ses ve görsel dönüşümleri ona ihtiyaç duymaz. *OpenH264 Video Codec provided by Cisco Systems, Inc.*
- **PDF küçültme:** Yalnızca taranmış sayfa görsellerini yeniden sıkıştırır (`120 dpi` alt sınır, kalite eşiği `>= 50`). İstenen bayt sınırına inemeyen belgelerde kaynak bozulmaz ve `cannotReach` hatası döner. İmzalı (`signed`) ve şifreli (`encrypted`) PDF'ler bilerek reddedilir.
- **En küçük pencere boyutu:** `520 × 420` CSS piksel (`tauri.conf.json`).
- **İmzasız paketler ve doğrulama:** v0.2.1 paketleri kod imzalı veya PGP imzalı **değildir**. `SHA256SUMS.txt` dosyası yalnızca dosya bütünlüğünü (bozulmaya karşı) doğrular, yayıncı kimliği kanıtlamaz. İmzalı dağıtım (GitHub Artifact Attestations / Cosign veya sürüm PGP imzası) sonraki sürümler için planlanmıştır.

## Kurulum (Linux `x86_64`, `glibc >= 2.35`)

Paketleri [v0.2.1 sürümünden](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.1) indirin.

<a id="requirements"></a>

### Paketlenen Bileşenler ve Sistem Bağımlılıkları

- **Her paketin içinde gelir:** `pathfinder`, `pf-ffmpeg`, `libmp3lame.so.0`, toplanan lisans ve telif bildirimleri (`licenses/app/`, `licenses/ffmpeg/`, `licenses/lame/`, `licenses/openh264/` ve AppImage'da `licenses/appimage/`), `THIRD_PARTY_LICENSES.md` ve `SOURCE-OFFER.txt`.
- **İsteğe bağlı, paketlenmez:** CPU ile H.264 kodlaması için Cisco'nun OpenH264 bileşeni (yalnızca siz onaylarsanız Cisco'dan indirilir: *Ayarlar*'dan ya da bir dönüşüm onu istediğinde çıkan pencereden).
- **İşletim sisteminizden beklenir (paketlenmez):** `glibc >= 2.35`, `libgtk-3`, `libwebkit2gtk-4.1` ve standart masaüstü kütüphaneleri (çoğu GTK masaüstünde hazırdır; `.deb` paketinde otomatik çözülür). Doğrudan `AppImage` bağlama için ayrıca FUSE 3 (`/dev/fuse` + `fusermount3`) gerekir; FUSE olmayan ortamlarda `--appimage-extract-and-run` kullanılır.

### 1. Bütünlük Doğrulaması (`SHA-256`)

Seçtiğiniz paketi ve `SHA256SUMS.txt` dosyasını indirip dosya bütünlüğünü doğrulayın:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```

> Not: `SHA256SUMS.txt` bozulmaya karşı bütünlük doğrulaması sağlar; v0.2.1 paketleri imzasızdır.

### 2. Debian / Ubuntu (`.deb`)

```sh
# Kurulum (Ubuntu 22.04+, Debian 12+)
sudo apt update
sudo apt install ./pathfinder_0.2.1_amd64.deb

# Uygulama menüsünden veya uçbirimden başlatma
pathfinder

# Güncelleme: yeni sürümün dosyasını aynı komutla kurun
sudo apt install ./pathfinder_0.2.1_amd64.deb

# Kaldırma (~/.local/share/pathfinder altındaki kullanıcı ayarları korunur)
sudo apt remove pathfinder
```

### 3. AppImage (`.AppImage`)

Doğrudan çalıştırma için FUSE 3 (`/dev/fuse` + `fusermount3`) gerekir; FUSE olmayan ortamlarda `--appimage-extract-and-run` ile çalışır:

```sh
chmod +x pathfinder-0.2.1-linux-x86_64.AppImage

# Doğrudan çalıştırma (FUSE)
./pathfinder-0.2.1-linux-x86_64.AppImage

# FUSE olmayan ortamlarda (ör. konteyner)
./pathfinder-0.2.1-linux-x86_64.AppImage --appimage-extract-and-run
```

Güncellemek için eski `.AppImage` dosyasının yerine yenisini koyun, kaldırmak için dosyayı silin (ayarlarınız `~/.local/share/pathfinder` altında kalır).

### 4. Taşınabilir Arşiv (`.tar.gz`)

```sh
tar -xzf pathfinder-0.2.1-linux-x86_64.tar.gz
./pathfinder-0.2.1-linux-x86_64/pathfinder
```

`pathfinder`, `pf-ffmpeg` ve `libmp3lame.so.0` aynı klasörde kalmalıdır. Güncellemek için açılan klasörü yenisiyle değiştirin, kaldırmak için silin.

<a id="windows"></a>

## Windows Önizlemesi (`x64`)

- **Dosyalar:** `Pathfinder-0.2.1-windows-x64-setup.exe` yalnızca sizin kullanıcınıza kurulur, yönetici izni istemez. `Pathfinder-0.2.1-windows-x64-portable.zip` kendi klasöründen çalışır.
- **İmzasız:** Windows "bilinmeyen yayıncı" uyarısı gösterebilir. Önce SHA-256 değerini karşılaştırın: `Get-FileHash .\Pathfinder-0.2.1-windows-x64-setup.exe`.
- **Akıllı Uygulama Denetimi (Smart App Control):** Windows 11'de açıksa imzasız uygulama çalışmayabilir ve Windows tek bir uygulamaya izin vermenize olanak tanımaz. Kapatmanızı önermiyoruz.
- **WebView2:** Arayüz, Windows 11'de hazır gelen Microsoft WebView2 bileşenini kullanır. Bilgisayarda yoksa kurulum programı onu Microsoft'tan indirir; kurulumsuz ZIP indirmez.
- **H.264:** Ekran kartında NVENC ya da Vulkan, olmazsa Windows'un kendi kodlayıcısı kullanılır. Cisco'nun OpenH264 bileşeni kullanılmaz. Kart meşgulse öteki videolar işlemcide yapılır. Windows "N" sürümlerinde Microsoft'un Medya Özellik Paketi (Media Feature Pack) gerekir.
- **Güncelleme:** Kurulum programı eski bir sürüm bulursa önce onun kaldırıcısını açar: *Kaldır*'a, bitince *Kapat*'a basın. Ayarlarınız kalır.
- **Henüz denenmeyenler:** Pathfinder'ın hiç kurulmadığı bir bilgisayara ilk kurulum, Windows 10, AMD ve Intel ekran kartları, "N" sürümleri ve WebView2'siz bilgisayarlar.

<a id="build"></a>

## Kaynaktan Derleme (Linux `x86_64`)

### Ön Koşullar (Yalnızca Derleme Makinesinde)

- Rust `stable` (`rustfmt` ve `clippy` bileşenleriyle)
- Node.js `22.22.2+` ya da `24.15+` ve `npm`
- Python 3
- C/C++ araç takımı (`gcc`, `g++`, `make`), `pkg-config`, `nasm`, `cmake`, `patch`, `bzip2`, `xz`, `gpg`, `gpgv`, `curl`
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
crates/pf-convert/    Görsel (raster/HEIC/AVIF/JXL/SVG/renk), PDF okuma/yazma/küçültme, Ses (symphonia/FLAC/Vorbis/WAV/LAME dlopen), Video (pf-ffmpeg + GPU), altyazı
crates/pf-office/     Word, Excel, PowerPoint, ODT ve ODS okuma; sayfaya dizme (Typst), PDF ve EPUB yazma
crates/pf-store/      Kalıcı ayarlar, profiller ve kullanım sıklığına göre hedef sıralaması
src-tauri/            Tauri 2 komutları, işçi denetleyicisi (--pf-worker), eşzamanlılık sınırı, sistem taraması, destek bağlantı izin listesi, isteğe bağlı bileşen indirme (--pf-component)
vendor/typst-layout/  Typst'in dizgi parçasının, Office kurallarına uyarlanmış kopyası (PATHFINDER.md)
src/                  React 19 + TypeScript + Tailwind v4 arayüzü (tr, en)
scripts/              Tekrarlanabilir pf-ffmpeg & LAME 4.1 derlemeleri, lisans üretici, check.sh, Linux paketleyici
```

- **Bağımlılık ve lisans güncelliği:** `Cargo.lock` veya `package-lock.json` değiştiğinde `python3 scripts/gen-licenses.py --write` çalıştırın; `THIRD_PARTY_LICENSES.md` güncel değilse `scripts/check.sh` hata verir.
- **Performans ölçümü:** Büyük geçici videoları SSD aşınmasını önlemek için RAM üzerinde (`tmpfs`, ör. `/dev/shm/`) tutun; ısınma + tekrarlı ölçüm alın ve işçi RSS, `pf-ffmpeg` RSS, eşzamanlı toplam bellek ile VRAM'i ayrı raporlayın.

## Güvenlik ve Gizlilik

- Dosyalarınız bilgisayarınızda kalır. WebView kısıtlıdır (`default-src 'self'`, `connect-src ipc: http://ipc.localhost`) ve `opener:allow-open-url` iznine sahip değildir.
- Ağa çıkan tek kod, Linux'ta Cisco'nun OpenH264 bileşenini indirir: ayrı bir süreçte, yalnızca `ciscobinary.openh264.org`'dan ve yalnızca siz onayladıktan sonra. Arayüz süreci, dönüştürme işçileri ve `pf-ffmpeg` ağı hiç kullanmaz.
- `pf-ffmpeg`, `--disable-network` ve yalnızca `file` / `pipe` protokolleriyle derlenir.
- **Metadata varsayılan olarak silinir.** *Konum ve cihaz bilgilerini çıktıya aktar* (gelişmiş mod) açılmadıkça çıktılarda şunlar bulunmaz: fotoğrafın EXIF'i (GPS konumu, kamera/telefon modeli, çekim tarihi, gömülü küçük resim), XMP ve IPTC; PNG/WebP metin parçaları; videonun kapsayıcı ve akış etiketleri (konum, cihaz, tarihler, başlıklar, handler adları, zaman kodu); kameranın H.264 ya da HEVC görüntünün içine yazdığı kayıtlar (çekim tarihi, konum, model); ses etiketleri ve kapak resmi; PDF küçültmede ve sayfa düzenlemede belge bilgileri, XMP ve gömülü JPEG'lerin EXIF'i. Office belgesinden üretilen PDF'e belgenin yazarı ve başlığı yazılmaz. E-kitaba kitabın adı yazılır. Yazar adı yalnızca e-kitap ayarları açıldıysa yazılır: daha önceki bir kitapta yazdığınız ad, yoksa belgedeki yazar orada hazır gelir ve silmezseniz kitaba girer. Doğru oynatma ve gösterim için gereken teknik alanlar kalır (yön piksellere uygulanır, renk profili sRGB'ye çevrilir, ses kanal düzeni, akış dili, bölüm zamanları ve başlıkları). Bu bir anonimleştirme değildir: içeriğin kendisinde görünen ya da duyulan değiştirilmez.
- Güvenlik açıklarını özel olarak bildirmek için [SECURITY.md](../SECURITY.md) dosyasına bakın.

## Katkı ve Yol Haritası

- Katkılar memnuniyetle karşılanır: [CONTRIBUTING.md](../CONTRIBUTING.md) ve [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md).
- Sürüm geçmişi için [CHANGELOG.md](../CHANGELOG.md), sonraki sürümler için [ROADMAP.md](../ROADMAP.md) (kod imzası, Flatpak/AUR/winget, video küçültme).

## Lisanslama

- **Pathfinder kaynak kodu:** **MIT** ([LICENSE-MIT](../LICENSE-MIT)) veya **Apache-2.0** ([LICENSE-APACHE](../LICENSE-APACHE)) altında çift lisanslıdır.
- **Ana `pathfinder` ikilisi:** Statik bağlı GPL/AGPL veya LGPL bağımlılık içermez. Statik bağlı Rust paketleri (Linux çalışma zamanındaki 21 `MPL-2.0` paketi dahil) ve gömülü arayüz bileşenleri (React, React DOM, `OFL-1.1` altında IBM Plex Sans, i18next, Tauri paketleri) `licenses/app/INDEX.md` içinde listelenir.
- **Paketlenen yan ikili, paylaşımlı kütüphane ve AppImage çalışma zamanı:**
  - `pf-ffmpeg` (ayrı süreç yan ikilisi): FFmpeg 9.1 ve FFmpeg projesinin henüz sürüme girmemiş 29 düzeltmesiyle ([`scripts/ffmpeg/patches`](../scripts/ffmpeg/patches); **LGPL-2.1-or-later**, `--enable-gpl`/`--enable-nonfree` yok) ve BSD/MIT/Zlib kodlayıcılarıyla derlenir. Windows derlemesinde ayrıca `libavcodec/mf_utils.h` dosyasında bizim yaptığımız küçük bir değişiklik vardır. Ayrıntılar: [docs/ffmpeg.md](ffmpeg.md) ve paket içindeki `licenses/ffmpeg/buildconf.txt`. `pf-ffmpeg` OpenH264 kodu içermez: yalnızca OpenH264 C API başlıkları (**BSD-2-Clause**) Pathfinder'ın kendi küçük yükleyicisine derlenir.
  - Cisco'nun OpenH264 ikilisi (isteğe bağlı, **dağıtılmaz**): *Ayarlar*'dan, sizin tarafınızdan, doğrudan Cisco'dan indirilir. Ona Cisco'nun [ikili lisansı](https://www.openh264.org/BINARY_LICENSE.txt) uygulanır (tam metin uygulamada ve `licenses/openh264/` altında). Cisco'nun H.264 patent lisansı yalnızca Cisco'nun ikilisini kapsar; diğer biçimler için [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).
  - `libmp3lame.so.0` (`dlopen` ile yüklenen paylaşımlı kütüphane): yamasız LAME 4.1 (**LGPL-2.0-or-later**); kullanıcı uyumlu bir derlemeyle değiştirebilir.
  - `AppImage` çalışma zamanı: AppImage `type2-runtime` 20251108 (**MIT**, `Copyright (c) 2004-23 probonopd`) ve içine statik bağlı `libfuse 3.15.0` (**LGPL-2.1-only**), `squashfuse 0.5.2` (`BSD-2-Clause`), `musl 1.2.5` (`MIT`), `zstd` (`BSD-3-Clause`), `zlib 1.4` (`Zlib`) ve `mimalloc` (`MIT`). Tüm özgün bildirimler `licenses/appimage/` altında yer alır.
- **Karşılık gelen kaynaklar ve çevrimdışı yeniden derleme:** İkili paketlere eşlik eden `pathfinder-0.2.1-corresponding-source.tar.gz` arşivi; FFmpeg 9.1, LAME 4.1 ve kodlayıcı kaynak arşivlerini (GPG imzalarıyla), AppImage `type2-runtime` + `libfuse 3.15.0` + `squashfuse 0.5.2` kaynaklarını ve Linux çalışma zamanındaki 21 `MPL-2.0` `.crate` arşivini içerir. FFmpeg ve LAME `PF_OFFLINE=1` ile çevrimdışı derlenebilir. AppImage çalışma zamanının özgün derleme tarifi ağ erişimi gerektirir.
- 7 sınıflı tam bağımlılık envanteri: [THIRD_PARTY_LICENSES.md](../THIRD_PARTY_LICENSES.md).
