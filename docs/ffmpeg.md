# ffmpeg yan ikilisi (`pf-ffmpeg`)

Video dönüşümleri için programla birlikte gelen ffmpeg. Bu belge ikilinin nasıl, neyden ve hangi lisanslarla üretildiğini anlatır.

## Kısaca

- `scripts/build-ffmpeg.sh` her şeyi kaynaktan derler: `target/pf-ffmpeg/<hedef-üçlü>/pf-ffmpeg` (+ `licenses/`, `buildconf.txt`). Önbellek `target/pf-ffmpeg/cache`; sürüm, sağlama, derleme ayarı, betik ya da derleyici değişmedikçe yeniden derlemez (0,1 sn).
- `npm run app` / `npm run release` önce betiği çalıştırır, ikiliyi `target/{debug,release}/pf-ffmpeg` olarak uygulamanın yanına kopyalar.
- `scripts/check.sh` `cargo test`'ten önce betiği çalıştırır ve `PF_FFMPEG=<yol>` dışa aktarır; video testleri onu kullanır.
- Sistemdeki `ffmpeg`'e hiçbir yerde başvurulmaz (yalnızca aşağıdaki kalite ölçümünde x264 karşılaştırması için).
- HDR → SDR ton eşleme ffmpeg 9.1'in kendi ölçekleyicisiyle (libswscale renk yönetimi) yapılır; zimg ya da libplacebo derlenmez (aşağıda "HDR → SDR ton eşleme").
- OpenH264: ikilide Cisco'nun kodu yok. Yalnızca OpenH264 C API başlıklarıyla derlenen küçük bir ara katman var; kullanıcı isterse uygulamanın Cisco'dan indirdiği resmi ikiliyi çalışma anında yükler (aşağıda "OpenH264 ara katmanı").
- Sudo istemez, sisteme bir şey kurmaz, ağa yalnızca kaynakları indirirken çıkar; `~/.local/share/pathfinder`'a dokunmaz.

Bu makinede kullanılan sürümler: gcc/g++ 16.2.1, GNU make 4.4.1, nasm 3.02, pkg-config 3.0.11, Python 3.14, GnuPG 2.4.9, GNU tar 1.35, xz 5.8.5, rustc 1.100.1, glibc 2.44. cmake bu betikte gerekmiyor (uygulamanın libFLAC/libopus paketleri için gerekiyor). Aynı anda iki çalıştırma `flock` ile sıraya girer.

Gereken araçlar (derleyen makinede): `gcc`, `g++`, `make`, `nasm`, `pkg-config`, `python3`, `curl`, `tar`, `xz`, `gzip`, `bzip2`, `ldd`, `sha256sum`, `strip`, `rustc` (hedef üçlüsü için); `patch`; imza denetimi için `gpg` + `gpgv` (yoksa betik durur, SHA-256 da zorunludur). `meson` ve `ninja` bu makinede yoktu: dav1d, libdrm ve libva bunları istediği için betik ikisini de sabit sürümden, doğrulayarak önbelleğe indirir (ninja kaynaktan `configure.py --bootstrap` ile derlenir, meson kurulmadan `meson.py` olarak çalışır). Bunlar ürüne girmez. Sisteme `meson`/`ninja` kurulsa da betik kendi sabit sürümlerini kullanır (tekrarlanabilirlik).

## Sürümler, kaynaklar, doğrulama

Bileşenlerin sürümleri 2026-12-20'de sabitlendi. SHA-256'lar betikte sabittir; her indirmede ve her derlemeden önce yeniden denetlenir.

| Bileşen | Sürüm | Kaynak | SHA-256 | Doğrulama |
|---|---|---|---|---|
| FFmpeg | 9.1 | `https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz` | `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433` | `.asc` imzası "FFmpeg release signing key" `FCF9 86EA 15E6 E293 A564 4F10 B432 2F04 D676 58D8` ile doğru (anahtar `https://ffmpeg.org/ffmpeg-devel.asc`) |
| OpenH264 | 2.7.0 | `https://github.com/cisco/openh264/archive/refs/tags/v2.7.0.tar.gz` | `5178775c8b440073e70920e97d195efff721c0e56d0a78cc82c919e95d54924d` | Cisco yalnızca etiket yayımlıyor (imza yok). Arşivin içi `v2.7.0` etiketinin (`1bca6231…`) git kopyasıyla dosyası dosyasına aynı |
| libvpx | 1.17.0 | `https://github.com/webmproject/libvpx/archive/refs/tags/v1.17.0.tar.gz` | `1020f184046187baa2985dbde38e0691f49c44088bca7a1842b0236c6081dc0a` | Asıl depo `chromium.googlesource.com/webm/libvpx`; arşivin içi oradaki `v1.17.0` etiketiyle (açıklamalı etiket `82615ff0`, işleme `6df3ec34…`, Jerome Jiang) dosyası dosyasına aynı. Etiket GPG imzalı değil |
| libopus | 1.6.1 | `https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz` | `6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1` | Xiph'in `SHA256SUMS.txt` dosyasındaki değerle aynı (Xiph imza yayımlamıyor). Uygulamadaki `opusic-sys`'in libopus'uyla aynı sürüm |
| dav1d | 1.5.5 | `https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz` | `ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e` | `.sha256` dosyasıyla aynı; `.asc` imzası "VideoLAN Release Signing Key" `65F7 C6B4 206B D057 A7EB 7378 7180 713B E58D 1ADC` ile doğru (anahtar `download.videolan.org/pub/keys/`) |
| LAME | 4.1 | `https://downloads.sourceforge.net/project/lame/lame/4.1/lame-4.1.tar.gz` | `9e429838b6f7d222c1c8b13aba22adf51a3dbb5e85ef835a1a9dc3d17967bb11` | SourceForge'un dosya sayfasında yayımlanan SHA-256 (ve RSS'teki MD5 `3b064bcf…`) ile aynı. Uygulamanın çalışma zamanında yüklediği `libmp3lame.so.0` (`scripts/build-lame.sh`) ile aynı sürüm |
| zlib | 1.4 | `https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.xz` | `4f11c512053d7bab8d9e9b89bde3575add3e4c50a383b42ef6cb837035fc5a7c` | `madler/zlib` v1.4 sürüm arşivi; `.asc` imzası Mark Adler `5ED4 6A67 21D3 6558 7791 E2AA 783F CD8E 58BC AFBA` ile doğru |
| libdrm | 2.4.134 | `https://dri.freedesktop.org/libdrm/libdrm-2.4.134.tar.xz` | `ac5e74d157830eb8bee44c6a6bf3ad49774ef0dd2a72bdad74a8f20308b52a95` | `.sig` imzası (34FF9526CFEF0E97A340E2E40FDE7BE0E88F5E48) |
| libva | 2.24.1 | `https://github.com/intel/libva/releases/download/2.24.1/libva-2.24.1.tar.bz2` | `eec6050b52876f229bd35e9df17cd31a06785e18e6f7990c445b584628483d67` | `.asc` imzası (421E5C3C1148E3DB9372378E8B99990502A81421) |
| Vulkan-Headers | 1.4.357.0 | `https://github.com/KhronosGroup/Vulkan-Headers/archive/refs/tags/vulkan-sdk-1.4.357.0.tar.gz` | `e87dce08116151f6b6d7de6b6faf41498e87e6cf848ff16fa3bd5402190ad4a3` | Git etiketiyle dosya dosya aynı (`e3b1eec`) |
| nv-codec-headers | 12.1.14.0 | `https://github.com/FFmpeg/nv-codec-headers/archive/refs/tags/n12.1.14.0.tar.gz` | `2fefaa227d2a3b4170797796425a59d1dd2ed5fd231db9b4244468ba327acd0b` | Git etiketiyle dosya dosya aynı (`1889e62`) |
| meson (yalnızca derleme) | 1.12.1 | `https://github.com/mesonbuild/meson/releases/download/1.12.1/meson-1.12.1.tar.gz` | `ab0a6ca09f8ef70c564c8241fb5a23957886a0b53fb58412b5e07eaf07dba743` | `.asc` imzası Jussi Pakkanen `19E2 D6D9 B46D 8DAA 6288 F877 C24E 631B ABB1 FE70` ile doğru |
| ninja (yalnızca derleme) | 1.13.2 | `https://github.com/ninja-build/ninja/archive/refs/tags/v1.13.2.tar.gz` | `974d6b2f4eeefa25625d34da3cb36bdcebe7fbce40f4c16ac0835fd1c0cbae17` | İmza yok; içi `v1.13.2` etiketinin (`3441b633…`) git kopyasıyla dosyası dosyasına aynı |

Genel anahtarlar `scripts/ffmpeg/keys/*.asc` içinde (yalnızca anahtar + öz imza, `export-minimal`); betik içe aktarınca parmak izini de karşılaştırır. Doğrulama kullanıcının anahtar halkasına dokunmaz (her seferinde geçici `GNUPGHOME`). VideoLAN anahtarının süresi 2027-08-01'de doluyor: sonraki dav1d sürümünde anahtar yenilenmeli.

GitHub etiket arşivlerinin baytları (GitHub'ın arşiv kararlılığı sözüne rağmen) ileride değişirse SHA-256 tutmaz ve betik durur; o zaman etiket yeniden git kopyasıyla karşılaştırılıp yeni sağlama yazılır.

Sürüm yükseltme: betikteki `SOURCES` satırını değiştir, yeni SHA-256'yı yayımlayanın sayfasından/imzalı arşivden al, bu tabloyu güncelle. Bir bileşenin sürümü ya da derleme işlevi değişince yalnızca o bileşen ve ffmpeg yeniden derlenir.

## Derleme

Kütüphaneler statik (`.a`) olarak önbellekteki `prefix/`'e kurulur, ffmpeg onlara statik bağlanır. `pkg-config` yalnızca bu `prefix`'e bakar (`PKG_CONFIG_LIBDIR`), sistem kütüphanesi karışmaz. Ortamdaki `CFLAGS`/`LDFLAGS` vb. temizlenir. Güvenilmeyen dosya çözen kod için ucuz sertleştirme: `-fstack-protector-strong -fstack-clash-protection` (her bileşen kendi en iyileştirme düzeyini korur).

| Bileşen | Ayarlar |
|---|---|
| zlib | `./configure --static` |
| OpenH264 | Cisco kodu **derlenmez**. Kaynak arşivinden yalnızca `codec/api/wels/{codec_api,codec_app_def,codec_def,codec_ver}.h` (BSD-2-Clause) kopyalanır; `scripts/ffmpeg/openh264-shim/pf_openh264.c` bu başlıklarla `gcc -std=c99 -O2 -fPIC -Wall -Werror` derlenip tek nesneli `libopenh264.a` olur. `openh264.pc`'yi betik yazar (`-lopenh264 -ldl -lpthread`). Ara katmanın SHA-256'sı tarife girer |
| libvpx | `--target=x86_64-linux-gcc --as=nasm --enable-static --disable-shared --enable-pic --enable-vp8 --enable-vp9 --disable-examples --disable-tools --disable-docs --disable-unit-tests` |
| libopus | `--disable-shared --enable-static --disable-doc --disable-extra-programs` (DRED/OSCE kapalı, varsayılan) |
| LAME | `--disable-shared --enable-static --disable-frontend --disable-decoder` (yalnızca kodlayıcı; mpglib çözücü yok) |
| dav1d | meson `--buildtype=release --default-library=static -Denable_tools=false -Denable_tests=false -Denable_examples=false` (8 ve 10/12 bit) |
| libdrm | Meson ile yalnızca çekirdek kütüphane, sürücüye özel kod kapalı |
| libva | Meson’da `shared_library` yerine `library` ve `--default-library=static`. `--sysconfdir=/etc` ile önbellek yolu ikiliye girmez. DRM açık, X11, GLX ve Wayland kapalı |
| Vulkan-Headers | `vulkan` ve `vk_video` başlıkları. FFmpeg 9.1 ile uyum için 1.4.357.0 seçildi |
| nv-codec-headers | `make install` başlıkları ve pkg-config kaydını yalnızca önbelleğe kurar |

GPU sürücüleri paketlenmez. VAAPI, dağıtımın DRI dizinlerini ve varsa `LIBVA_DRIVERS_PATH` ayarını kullanır. Vulkan ve NVENC çalışma sırasında yüklenir. Sürücü eksikse CPU kodlaması çalışabilir. `scripts/ffmpeg/check-gpu.sh` kart olmadan da üç H.264 kodlayıcısının varlığını ve GPU kitaplıklarına doğrudan bağlanılmadığını sınar. Gerçek donanım sınaması ayrı yapılır.

ffmpeg yapılandırması (`pf-ffmpeg -buildconf`; derleme dizini yolu ikiliye girmesin diye `<pf-cache>` ile değiştirilir):

```
--disable-gpl --disable-nonfree --disable-version3
--disable-autodetect --enable-pthreads --enable-zlib
--disable-network --disable-protocols --enable-protocol='file,pipe'
--disable-devices --disable-ffplay --disable-ffprobe --disable-doc --disable-debug
--enable-indev=lavfi
--disable-demuxer='hls,concat,image2,mlv,vobsub'
--enable-static --disable-shared
--enable-libopenh264 --disable-decoder=libopenh264 --enable-libvpx --enable-libopus --enable-libdav1d --enable-libmp3lame
--enable-vaapi --enable-libdrm --enable-vulkan --enable-ffnvcodec --enable-nvenc
--extra-version=pathfinder
--pkg-config=pkg-config --pkg-config-flags=--static
--extra-cflags='-I<pf-cache>/prefix/include -fstack-protector-strong -fstack-clash-protection'
--extra-ldflags='-L<pf-cache>/prefix/lib -static-libgcc'
```

Gerekçeler:

- `--disable-autodetect`: sistemde bulunan ne varsa (VAAPI, Vulkan, X11, ALSA, iconv, SDL…) sessizce bağlanmasın; ikili her makinede aynı olsun. Bu iş parçacıklarını da kapattığı için `--enable-pthreads`, PNG/zlib sıkıştırmalı MKV/MOV başlıkları için `--enable-zlib` açıkça verilir.
- Bileşen kümesi: ffmpeg'in varsayılanı (bütün yerleşik kodlayıcı/çözücü/kap/süzgeçler) eksi kapatılanlar. Küçültmek mümkün ama kazanç az (ikili 37 MB) ve eksik bir çözücü ancak kullanıcı dosyasında fark edilir.
- Kapatılan çözümleyiciler girdinin **başka dosyaları açmasına** yol açanlar: `hls` (oynatma listesindeki parçalar), `concat` (birleştirme listesi), `image2` (`%d` kalıbıyla resim dizisi), `mlv` (kardeş `.M00…` dosyaları), `vobsub` (`.idx` yanındaki `.sub`). `dash` ve `imf` libxml2 gerektirdiği için zaten yok. `mov`'un dış başvuruları (`enable_drefs`) varsayılan olarak kapalı; motor açmamalı. Böylece dönüştürülen bir dosya başka bir dosyayı ya da ağ kaynağını yükletemez.
- `ffprobe` yok: motor `ffmpeg -i` çıktısı ve `-progress` ile çalışıyor.
- Cihazların hepsi kapalı, yalnızca `lavfi` açık: donanım değil, süzgeçten kaynak üretir (`testsrc2`, `sine`, `anullsrc`…). Testler örnek videoyu sistem ffmpeg'i olmadan, depoya ikili koymadan üretebilsin diye. İçerikten kendiliğinden seçilmez; yalnızca `-f lavfi` açıkça verilirse çalışır.

Betik bitirmeden önce ikiliyi denetler, tutmazsa çıktı yazmaz: protokoller tam olarak `file` ve `pipe`; `-buildconf`'ta `--enable-gpl/nonfree/version3` yok; `-L` "GNU Lesser General Public License" diyor; `ldd`'de glibc dışında kütüphane yok. İkili önce geçici adla yazılır, denetimden sonra yerine taşınır.

Tekrarlanabilirlik: ortam temizlenir, `SOURCE_DATE_EPOCH=0`, `LC_ALL=C`; dizin yolları ikiliden çıkarılır; `GIT_CEILING_DIRECTORIES` ile OpenH264/libvpx/dav1d'nin sürüm betiklerinin üstteki Pathfinder deposunun işleme kimliğini gömmesi önlenir (ilk denemede OpenH264 `1114dc2+M` gömmüştü). Bu makinede iki ayrı dizinde soğuktan yapılan iki derleme bit bit aynı ikiliyi verdi.

## GPU destekli sonuç (x86_64 Linux)

Masaüstünde ikili 40 392 048 bayt. İki bağımsız derleme dizininde libva yapılandırma yolunu düzelttikten sonra elde edilen ikililer aynı. Dinamik bağlantılar ve protokol listesi değişmedi.

## GPU öncesi sonuç (x86_64 Linux)

- Boyut: 37 MB (38 114 416 bayt, `strip --strip-all`).
- `ldd`: yalnızca `linux-vdso`, `libm.so.6`, `libmvec.so.1` (glibc'nin vektör matematik kütüphanesi), `libc.so.6`, `ld-linux-x86-64.so.2`. libstdc++ ve libgcc statik. PIE, `TEXTREL` yok.
- Protokoller: girdi `file`, `pipe`; çıktı `file`, `pipe`.
- Kodlayıcılar 180, çözücüler 509, kaplar 184/353 (yazma/okuma, `lavfi` dahil), süzgeçler ~445. İstenenler: `libopenh264`, `libvpx-vp9` (+ `libvpx` VP8), `libopus`, `aac`, `mpeg4`, `gif`, `flac`, `pcm_*`, `libmp3lame`, `ac3`; çözücülerde `h264`, `hevc`, `vp8`, `vp9`, `mpeg2video`, `mpeg4`, `prores`, `aac`, `mp3`, `opus`/`libopus`, AV1 için `libdav1d`; kaplar `mp4`, `mov`, `ipod` (m4a), `matroska`, `webm`, `avi`, `gif`, `mp3`, `wav`, `ogg`, `flac`, `image2pipe`, `rawvideo`; süzgeçler `scale`, `fps`, `palettegen`, `paletteuse`, `aresample`, `format`, `transpose`, `setpts`, `trim`/`atrim` (döndürme meta verisi ffmpeg komutunda varsayılan olarak uygulanır: `autorotate`).
- glibc: ikili derlendiği makinenin glibc'sini ister (burada 2.44; `cosh`/`sinh` 2.44, bazı `*f` matematik işlevleri 2.43 sürümlü). Uygulama ikilisi için de aynısı geçerli; yayın derlemesi eski bir glibc'li ortamda (ör. kapsayıcıda) yapılmalı. Bkz. "Açık işler".
- Derleme süresi (16 çekirdek, makinede başka derleme de çalışırken): soğuk, indirme dahil 2 dk 11 sn (ninja 15, OpenH264 12, opus 11, dav1d 12, libvpx 9, ffmpeg 63 sn); önbellekten 0,1 sn. İndirmeler ~100 MB (OpenH264 arşivi tek başına 60 MB: test dosyaları içeriyor), önbellek toplam ~700 MB.

## Lisanslar

| Bileşen | Lisans | Not |
|---|---|---|
| libdrm, libva | MIT | Statik. libdrm kaynak dosyalarındaki bildirimler ayrı saklanır |
| Vulkan-Headers | Apache-2.0 / MIT | Yalnızca başlıklar |
| nv-codec-headers | MIT | Yalnızca başlıklar |
| FFmpeg | LGPL-2.1-or-later | `--enable-gpl`/`--enable-nonfree`/`--enable-version3` yok: bütün ikili LGPL 2.1+ |
| LAME (libmp3lame) | LGPL-2.0-or-later | |
| OpenH264 (yalnızca C API başlıkları) | BSD-2-Clause | İkiliye yalnızca başlıklardan gelen tür ve sabitler girer; OpenH264 kodlayıcı kodu yok. Ara katman (`pf_openh264.c`) bizim kodumuz: MIT OR Apache-2.0 |
| Cisco OpenH264 ikilisi | Cisco BINARY_LICENSE | **Dağıtılmaz.** Kullanıcı isterse uygulama Cisco'dan indirir. Cisco'nun H.264 patent lisansı yalnızca bu ikiliyi kapsar (`docs/OPENH264-LICENSING.md`) |
| libvpx | BSD-3-Clause + Google'ın patent izni (`PATENTS`) | |
| libopus | BSD-3-Clause | |
| dav1d | BSD-2-Clause | |
| zlib | Zlib | |
| meson, ninja | Apache-2.0 | yalnızca derleme aracı, dağıtılmaz |

Bütün metinler derlemede `target/pf-ffmpeg/<üçlü>/licenses/` altına kopyalanır; yayın paketi bunları içermeli.

### Uygulanan yamalar

FFmpeg 9.1'den sonra FFmpeg deposuna giren ama henüz bir sürümde olmayan 29 düzeltme (01–29) `scripts/ffmpeg/patches` içindedir. Kod değişiklikleri upstream commit'leriyle aynıdır; başlıklardaki e-posta adresleri çıkarıldı. Her dosyanın ilk satırında upstream commit numarası yazar. 30 bizim ekimizdir. Yama tam oturmazsa derleme durur.

| Dosyalar | Konu | Kaynak dal |
|---|---|---|
| 01–03, 06–10 | CAF çözümleyicisi: sınır ve taşma denetimleri | `release/9.1` |
| 04, 11, 12 | HEVC: use-after-free, dizi dışı okuma | `release/9.1` |
| 05 | ALAC: geçersiz örnek hızı | `release/9.1` |
| 13 | ProRes RAW: use-after-free | `release/9.1` |
| 14–25 | VVC/H.266 ve SEI: dizi dışı yazma ve okuma, use-after-free, sıfıra bölme, aşırı bellek | `release/9.1` |
| 26, 27 | JPEG-LS: ilklenmemiş bellek (CVE-2026-125243), taşma | `master` |
| 28, 29 | `paletteuse`: sonsuz özyineleme (CVE-2026-156415) | `master` |
| 30 | `drop_user_data` bit akışı süzgeci: kopyalanan H.264/HEVC'nin içindeki kullanıcı verisini (SEI tür 5) siler | bizim |

`drop_user_data`: AVCHD kameralar (`MDPM` kaydı), araç kameraları ve kimi kodlayıcılar çekim tarihini, konumu, kameranın ya da ekran kartının adını görüntü akışının içine yazar; kabın etiketleri atılsa da akış kopyasında kalır. Süzgeç yalnız bu iletileri çıkarır, gerisini bayt bayt geçirir; çözülemeyen birime dokunmaz. x264'ün sürüm iletisi kalır (çözücüler eski sürümlerin hatalarını ona bakıp düzeltir). 1,2 milyon kurma akışta sonuç beklenenle bayt bayt aynı, 1,2 milyon bozulmuş akışta bellek denetleyicisi (ASan, UBSan) hata vermedi.

01–29'u içeren bir FFmpeg sürümü çıkınca o yamalar kaldırılır. `swscale` renk dönüşümündeki çökme (CVE-2026-150003) için upstream düzeltmesi yok; motor giriş renk birincillerini hep açıkça verdiği için denemelerde tetiklenmedi.

### Dağıtırken LGPL

`pf-ffmpeg` uygulamadan ayrı bir program; Pathfinder onu yalnızca süreç olarak çalıştırır, ffmpeg kitaplıklarıyla bağlanmaz. Bu yüzden LGPL yükümlülükleri Pathfinder'ın kendi koduna (MIT OR Apache-2.0) geçmez; yükümlülükler `pf-ffmpeg`'in kendisi için geçerlidir. ffmpeg ve LAME bu ikilinin içine **statik** bağlı olduğundan LGPL 2.1 §6 gereği kullanıcı ikiliyi değiştirilmiş bir ffmpeg/LAME ile yeniden üretebilmelidir. Bunu sağlayan:

1. Dağıtılan ikiliye karşılık gelen kaynakların tamamı: bu betik + `scripts/ffmpeg/check-gpu.sh` + `scripts/ffmpeg/keys` + `scripts/ffmpeg/patches` ve betikteki sabit arşivler (FFmpeg, LAME ve BSD/MIT/Zlib kütüphaneleri). `scripts/package-linux.sh` bunların tamamını `pathfinder-<sürüm>-corresponding-source.tar.gz` içinde paketler ve `PF_OFFLINE=1 PF_DOWNLOADS_DIR=<tarballs>` ile tamamen çevrimdışı yeniden derlenebilir.
2. Yapılandırma satırı (yukarıda ve `buildconf.txt`'te). ffmpeg kaynağına `scripts/ffmpeg/patches` içindeki yamalar uygulanır (aşağıda).
3. Lisans metinleri (`licenses/`) pakette.
4. ffmpeg'in denetim listesine göre: indirme sayfasında "This software uses code of FFmpeg licensed under the LGPLv2.1 and its source can be downloaded here" bağlantısı; "Hakkında" bölümünde "FFmpeg kitaplıklarını LGPLv2.1 altında kullanır"; tersine mühendislik yasağı yok (zaten MIT/Apache); yazımı "FFmpeg". Kullanıcı `pf-ffmpeg`'i kendi derlediğiyle değiştirebilir (uygulama dosyayı adıyla çağırır).
5. GPL hiçbir parça yok (`libx264` vb. yok; CPU ile H.264 kodlaması isteğe bağlı Cisco OpenH264 bileşeniyle).

`pf-ffmpeg` adı ffmpeg'in "önek/sonek eklemek serbest" kuralına uyuyor.

## OpenH264 ara katmanı

Mimari ve gerekçe: `docs/OPENH264-ARCHITECTURE.md`. Lisans: `docs/OPENH264-LICENSING.md`.

- FFmpeg'in `libopenh264` kodlayıcısı derleme anında yalnızca `WelsCreateSVCEncoder`, `WelsDestroySVCEncoder` ve (configure denetimi için) `WelsGetCodecVersion` ister. Bunları `scripts/ffmpeg/openh264-shim/pf_openh264.c` sağlar; geri kalan her şey gerçek kütüphanenin işlev tablosundan gider. Bunun için FFmpeg'e yama gerekmez.
- Ara katman kütüphaneyi yalnızca `PF_OPENH264_FD` ortam değişkenindeki dosya tanıtıcısından yükler (`dlopen("/proc/self/fd/N")`); yol, `PATH` ya da `LD_LIBRARY_PATH` araması yok. Tanıtıcıyı dönüştürme işçisi verir: Cisco ikilisini mühürlü bir memfd'ye kopyalar ve SHA-256'sını orada denetler.
- `WelsGetCodecVersionEx` derlenen başlıkların sürümüyle (2.7) uyuşmazsa kütüphane bırakılır. Kütüphane yoksa ya da yüklenemezse kodlayıcı "Unable to create encoder" ile açılmaz (`pf-openh264:` iletisi); ffmpeg'in geri kalanı etkilenmez.
- `libopenh264` çözücüsü kapalı (`--disable-decoder=libopenh264`): H.264 FFmpeg'in yerleşik `h264` çözücüsüyle çözülür.
- `pf-ffmpeg` `libopenh264.so`'ya dinamik bağlı değil (`DT_NEEDED`'de yok): bileşen kurulu olmasa da ikili açılır.
- Cisco'nun ikilisi hiçbir pakette, depoda ya da derleme önbelleğinde yok; derleme ve paketleme betikleri onu hiç indirmez. Testler onu yalnızca `PF_TEST_OPENH264` ile yolundan okur; yoksa ilgili testler "ATLANDI" yazar.
- Paket doğrulaması (`scripts/verify-linux-packages.py`): `pf-ffmpeg`'de OpenH264 kodlayıcı kodu yok, ara katman izi (`pf-openh264:`, `PF_OPENH264_FD`) var, `DT_NEEDED`'de `libopenh264` yok, `buildconf.txt` ağ kapalı ve yalnızca `file`/`pipe` ile ikiliyle birebir aynı; hiçbir paket dosyasında (iç kaynak arşivleri dahil) Cisco ikilisi yok (ad, SONAME, SHA-256, `.bz2` içi). Paketsiz öz-test: `python3 scripts/verify-linux-packages.py --self-test-gates --ffmpeg <pf-ffmpeg> [--app <pathfinder>]`.

## Motor için notlar

- Girdi ve çıktı yollarına `file:` öneki verilmeli: yalnızca `file` ve `pipe` protokolü olsa da `pipe:1` gibi başlayan bir dosya adı stdin/stdout sanılabilir.
- OpenH264 yalnızca `yuv420p` alır: 10 bit, 4:2:2, 4:4:4 kaynaklarda `-pix_fmt yuv420p` (ya da `format` süzgeci) gerekir; yuv420p tek sayılı genişlik/yükseklik kabul etmez (`scale=trunc(iw/2)*2:trunc(ih/2)*2`).
- OpenH264'te `-g` verilmezse periyodik anahtar kare yok (yalnızca ilki): uzun videoda atlama yavaşlar. Aşağıdaki önerilen ayarlarda `-g` var.
- `-rc_mode off` ffmpeg sarmalayıcısında sabit QP vermez (OpenH264'ün `iDLayerQp`'sini ayarlamıyor, hep 26 kalır); sabit kalite için `-rc_mode quality -qmin Q -qmax Q` kullanılır (ölçümlerde QP gerçekten değişiyor, `-b:v` sonucu değiştirmiyor).
- OpenH264'ün varsayılan profili **Constrained Baseline** (CAVLC): `-profile:v high` verilince CABAC açılır, aynı kalitede dosya %6–15 küçülür.
- OpenH264'te `-threads` etkisiz (1, 2, 4, otomatik: aynı çıktı, aynı süre); tek çekirdekte bile 1080p'de ~350 kare/sn.
- Tek sayılı boyutlarda OpenH264 sessizce 1 piksel kırpıyor (641×361 → 640×360); boyut korunacaksa yukarıdaki `scale`.
- HDR → SDR: `scale`'e `intent=perceptual` verilmezse ton eşleme yapılmaz (kırpılır); ayrıntı yukarıda.
- Döndürme: yeniden kodlamada `autorotate` görüntüyü döndürür (1280×720 + 90° → 720×1280, döndürme bilgisi kalkar); akış kopyasında döndürme bilgisi (display matrix) aynen taşınır.
- Denendi (bu ikiliyle, `-f lavfi` kaynaklarla): MP4 (OpenH264 + AAC, `+faststart`), WEBM (VP9 + Opus), MKV/MOV akış kopyası, AVI (mpeg4 + MP3 ve AC-3), GIF (`fps=15`, en çok 640 px, `palettegen`/`paletteuse`), MP3, M4A, WAV, FLAC, OGG/Opus, `pipe:1`'e ham PCM, 4K H.264, 10 bit → yuv420p, AV1 (dav1d) ve VP9 girdisi, `-progress pipe:1`. `http://` girdisi "Protocol not found", HLS listesi ve ffconcat dosyası "Invalid data" ile reddediliyor.

## HDR → SDR ton eşleme (2026-12-20)

HDR video (PQ/HLG; Dolby Vision 8.x/7'nin taban katmanı) yeniden kodlanırken SDR BT.709'a eşlenir (motor: `crates/pf-convert/src/video/hdr.rs`).

**Yol: ffmpeg'in `scale` süzgeci, `intent=perceptual`.** ffmpeg 9.1'in yeni libswscale'i renk yönetimi içeriyor (`libswscale/cms.c`, `lut3d.c`; libplacebo'nun yazarının taşıması, LGPL): PQ ve HLG EOTF'si (HLG'de BT.2100 OOTF), IPT uzayında algısal ton eğrisi (ST 2094-40 tarzı diz noktası; libplacebo'nun "spline"ı), algısal gam eşleme (BT.2020 → BT.709), 3B LUT ile, dilimli iş parçacığıyla. Kaynağın tepe parlaklığı karedeki HDR yan verisinden (ana ekran bilgisi, HDR10+) okunur; yoksa PQ'da 10 000, HLG'de 1000 nit. Yeni bileşen, yeni lisans, derleme değişikliği yok; ikili aynı kaldı.

Motorun komutu (örnek, PQ, ölçülen tepe 640 nit, P3 ana ekran):

```
pf-ffmpeg … -mastering_display:0 'G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(6400000,1)' -f mov -i file:… \
  -filter:0 'scale=w=trunc(iw/2)*2:h=trunc(ih/2)*2:in_color_matrix=bt2020nc:in_range=tv:in_primaries=bt2020:in_transfer=smpte2084:out_color_matrix=bt709:out_range=tv:out_primaries=bt709:out_transfer=bt709:intent=perceptual,format=yuv420p' …
```

- `intent` belirtilmezse varsayılan `relative_colorimetric`'tir: ton eşleme yapılmaz, SDR beyazının (203 nit) üstü kırpılır (ölçümde parlak sahnelerde ΔE 5–10). `perceptual` şart.
- Kaynak (`in_*`) açıkça verilir: kareye renk etiketi yazılmamış Dolby Vision tabanı da doğru okunur ve kaynakla hedef farklı verildiği için süzgeç HDR yan verisini (ana ekran, içerik ışık düzeyi, Dolby Vision) çıktıdan siler; çıktı BT.709 etiketli olur.
- Bellek: HDR yolunda çözücü `-threads 4` ile çalışır; çözücünün kare iş parçacıkları yavaş eşlemenin önünde 10/12 bit kareleri biriktiriyordu (4K → WEBM 1,79 → 1,27 GB).
- Tepe: ölçekleyicinin tepe için başka ayarı yok; ffmpeg 9.1'in giriş seçeneği `-mastering_display` (akış başına, `side_data_prefer_packet` ile bitstream'deki SEI'yi de geçersiz kılar) kaynağın ana ekran bilgisini değiştirir. Motor PQ'da önce anahtar karelerden gerçek tepeyi ölçer, onu bu yolla verir (ana renkler dosyanınki, yoksa kabınki). Bozuk ana ekran bilgisi (ör. tepe −6 777 216 nit, ana renkler (1, 1)) ölçekleyicide görüntüyü siyaha çeviriyordu; motor böyle bilgiyi her zaman değiştirir.
- HLG'de tepe verilmez: ölçekleyici HLG OOTF'sini (gama 1,2 + 0,42·log10(Lw/1000)) aynı değerden hesaplar; değiştirmek görüntünün tonunu bozar.
- GIF'te eşleme küçültmeyle aynı `scale` adımında (küçük karede) yapılır; çıktı RGB olduğu için matris/aralık verilmez.

**Değerlendirilip alınmayanlar:**

- **zimg + `tonemap`** (zscale ile doğrusallaştırma): sistem ffmpeg'i 8.0.1 + zimg 3.0.6 ile ölçüldü (zimg derlenseydi süzgeçler aynı olurdu). `tonemap` her kanala ayrı uygulanıyor: parlak doygun renklerde ton kayması (kırmızı/turuncu sahnede ΔE 5,4/8,6, swscale 2,9), `mobius`/`reinhard` sahneyi 10–22 L* parlatıyor. Kalitede kazanç yok; derleme hattına C++ kütüphanesi (autotools: autoconf/automake/libtool), yeni kaynak doğrulaması getirirdi.
- **zimg'siz `tonemap` + `colorspace`/`scale` doğrusallaştırma:** `colorspace` süzgeci PQ/HLG bilmiyor; `scale`'in doğrusal çıktısı (`out_transfer=linear`) SDR beyazının biraz üstünde (≈250 nit) 1,0'da kırpılıyor, `tonemap`'e HDR aralığı hiç ulaşmıyor (ölçüm: ΔE 9–15, 10–15 L* karanlık). Bu yol mümkün değil.
- **libplacebo:** başvuru olarak kullanıldı (sistem ffmpeg'i, Mesa lavapipe üzerinde CPU'da). Ürüne girmesi Vulkan yükleyicisi + GPU sürücüsü ister; sürücü yoksa CPU'ya dönmenin tek yolu lavapipe'ı (LLVM'li Mesa) da paketlemek; CPU'da swscale'den 2–14 kat yavaş. Statik derleme hattına sığmıyor, kazanç küçük (swscale libplacebo'ya ΔE 1–3 yakın).
- **Dolby Vision profil 5** (IPT-PQ-c2): RPU'daki yeniden biçimlendirmeyi yalnızca libplacebo uyguluyor; CPU yolunda yok. Kodlamada `hdr` hatası kalır; kopya serbest.

Yükseltirken: ffmpeg sürümü değişince `cargo test -p pf-convert --test video` HDR bölümü (renkler, etiketler, tepe ölçümü, Dolby Vision) ve rapordaki ölçüm yeniden çalıştırılmalı; swscale'in renk yönetimi gelişmeye devam eden bir bölüm.

## Kalite ölçümü (2026-12-20)

Karşılaştırma: sistemdeki ffmpeg n9.1'in x264'ü, `-crf 23 -preset medium` (yalnızca ölçüm için; ürüne girmez). Ölçüt: sistem ffmpeg'inin `libvmaf`'ı (VMAF v0.6.1, PSNR-Y, SSIM), kare kare hizalı. Kaynaklar kayıpsız FFV1'e çözülüp oradan kodlandı (gerçek kaynaklar bizim ikiliyle çözüldü: H.264, AV1/dav1d, VP9). Yalnızca video, ses yok. Klipler:

- `bear` 1280×720 29,97 kare/sn 2,8 sn: gerçek kamera görüntüsü (bir Rust paketinin örnek dosyası).
- `heroic` 1280×720 ~30 kare/sn ilk 20 sn: oyun arayüzü kaydı, AV1 (sistemdeki bir uygulamanın tanıtım videosu).
- `mandelbrot` 1280×720 30 kare/sn 10 sn: sürekli değişen ince ayrıntı (zor).
- `testsrc2` 1920×1080 30 kare/sn 10 sn: yapay desen.
- `steam` 1920×1200 60 kare/sn 5 sn: arayüz animasyonu, VP9 (çok kolay).

### H.264: OpenH264 ve x264 CRF 23

kb/s ve VMAF (parantezde SSIM). OpenH264 ayarı: `-profile:v high -rc_mode quality -qmin Q -qmax Q -g 250`.

| Klip | x264 CRF 23 | OpenH264 QP 22 | **QP 24** | QP 26 |
|---|---|---|---|---|
| bear | 2170 · 99,14 (0,9966) | 4745 · 99,65 | **3633 · 98,96** (0,9948) | 2822 · 97,27 |
| heroic | 316 · 96,26 (0,9991) | 352 · 94,54 | **301 · 93,40** (0,9966) | 258 · 91,90 |
| mandelbrot | 5665 · 89,89 (0,9972) | 13447 · 95,45 | **11282 · 93,72** (0,9969) | 9439 · 91,65 |
| testsrc2 | 6369 · 96,49 (0,9994) | 12398 · 98,16 | **10683 · 97,56** (0,9996) | 9219 · 96,94 |
| steam | 134 · 95,95 (1,0000) | 424 · 97,09 | **352 · 96,93** (1,0000) | 295 · 96,70 |

- QP 24'te VMAF farkı x264'e göre −0,2 / −2,9 / +3,8 / +1,1 / +1,0; dosya boyu ×1,67 / ×0,95 / ×1,99 / ×1,68 / ×2,6. Yani "yaklaşık CRF 23 kalitesi" için OpenH264 ortalama 1,5–2 kat büyük dosya üretiyor; arayüz kaydında (`heroic`) QP 20'de bile x264'e yetişmiyor (95,25).
- CABAC'sız varsayılan profil (Constrained Baseline) aynı QP'de %6–15 daha büyük.
- Bit hızı kipi (`-rc_mode bitrate`, piksel başına 0,04/0,07/0,10 bit) daha kötü: zor içerikte çöküyor (mandelbrot 0,10 bpp = 2,8 Mb/s'de VMAF 67), kolay içerikte hedefi tutturamıyor. `quality` kipinde `-qmin 24 -qmax 32` + hedef bit hızı karması da sabit QP'den kötü çıktı (heroic 91,6, mandelbrot 82,7).
- Hız (CPU süresi; makinede başka derleme de çalışıyordu, duvar saati gürültülü): heroic tamamı (80 sn 720p, AV1 çözme dahil) x264 20,5 sn CPU / 2,5 sn duvar, OpenH264 2,6 sn CPU / 1,6 sn duvar; testsrc2 1080p 10 sn x264 10,1 / 1,3 sn, OpenH264 1,9 / 0,8 sn. OpenH264 x264 medium'dan 4–8 kat az CPU harcıyor, tek iş parçacığıyla bile gerçek zamanın çok üstünde.

> **Güncel (2026-12-20, gerçek kamera içeriğiyle yeniden ölçüldü):** motor bu öneriyi değil, sabit QP 24 tabanı + QP 30 tavanı + hedef bit hızını kullanır (`-rc_mode quality -qmin 24 -qmax 30 -b:v <0,24 bit/piksel>`). Sabit QP 24 gerçek, ayrıntılı 1080p50/4K içerikte bit hızını x264'ün 3–7 katına çıkarıyor (143 / 255 Mb/s). VP9 de `deadline realtime -cpu-used 8 -lag-in-frames 0` oldu (aynı VMAF, 5–15 kat az CPU, 4K'da bellek 1,5 GB tavanının altında). Aşağıdaki öneri ilk (yapay/kolay kliplerle) ölçümün kaydıdır. `-threads`'in etkisiz olmasının nedeni OpenH264'ün tek dilimle kodlaması.

**Öneri (H.264, ilk ölçüm):** `-c:v libopenh264 -profile:v high -rc_mode quality -qmin 24 -qmax 24 -g 250 -pix_fmt yuv420p`. QP çözünürlükten bağımsız (CRF gibi) olduğundan çözünürlüğe göre formül gerekmiyor. Daha küçük dosya istenirse QP 26 (VMAF 0,2–2 düşük, dosya %14–22 küçük). `-b:v` gerekmez.

### VP9: libvpx CRF

`-c:v libvpx-vp9 -b:v 0 -crf C -deadline good -cpu-used 4 -row-mt 1`; kb/s · VMAF.

| Klip | x264 CRF 23 | VP9 CRF 28 | **CRF 32** | CRF 36 | CRF 32, `-cpu-used 2` | CRF 32, varsayılan hız |
|---|---|---|---|---|---|---|
| bear | 2170 · 99,14 | 2678 · 99,72 | **2014 · 99,17** | 1502 · 97,86 | 1946 · 99,16 | 1963 · 99,27 |
| heroic | 316 · 96,26 | 303 · 96,11 | **259 · 95,67** | 216 · 94,93 | 249 · 95,79 | 243 · 95,85 |
| mandelbrot | 5665 · 89,89 | 9822 · 94,98 | **7996 · 93,22** | 6323 · 90,96 | 7889 · 93,30 | 7452 · 93,50 |
| testsrc2 | 6369 · 96,49 | 8848 · 98,15 | **7273 · 97,49** | 5712 · 96,56 | 7062 · 97,55 | 6756 · 98,01 |
| steam | 134 · 95,95 | 265 · 97,21 | **220 · 97,07** | 181 · 96,85 | 216 · 97,14 | 205 · 97,14 |

- CRF 32'de VMAF x264 CRF 23'e göre +0,0 / −0,6 / +3,3 / +1,0 / +1,1; boyut ×0,93 / ×0,82 / ×1,41 / ×1,14 / ×1,6. Sözleşmedeki `-crf 32` doğru yer.
- `-cpu-used 4` varsayılana göre VMAF'ta 0,1–0,5 kayıp, boyutta %2–8 artış; buna karşılık 2–8 kat hızlı (heroic 80 sn: 17 sn / 32 sn duvar; testsrc2 1080p: 3,9 sn / 29,6 sn). VP9 yine de x264 medium'dan 3–7 kat yavaş.

**Öneri (VP9, ilk ölçüm; yerini `realtime`/`cpu-used 8`/`lag-in-frames 0` aldı, yukarıdaki nota bakın):** `-c:v libvpx-vp9 -b:v 0 -crf 32 -deadline good -cpu-used 4 -row-mt 1`, ses `-c:a libopus -b:a 128k`.

## Windows

Uygulama MSVC ile (`x86_64-pc-windows-msvc`), `pf-ffmpeg.exe` ve `libmp3lame.dll` Linux'ta kapsayıcı içinde MinGW-w64 ile derlenir. Linux'taki gibi `pf-ffmpeg` ayrı bir süreç, LAME ise çalışma anında yüklenen kitaplıktır.

1. Linux'ta: `scripts/build-ffmpeg-windows.sh` (Docker ister). Çıktı `target/windows-yan`; Windows makinesinde aynı yere kopyalanır.
2. Windows'ta denetim: `scripts\windows\check.ps1` (Rust, NASM, CMake, Visual Studio C++ araçları, Node ve Python gerekir).
3. Windows'ta paket: `scripts\windows\package.ps1`. Çıktı `target\windows-paket\cikti`: kurulum programı (kullanıcıya özel, yönetici izni istemez) ve kurulumsuz ZIP. İkisi de imzasızdır; Windows ilk açılışta SmartScreen uyarısı gösterebilir.
4. Paket denetimi: `scripts/windows/verify-package.py` (paket betiği kendisi çağırır). Yan ikililerin SHA-256'sı, DLL içe aktarımları, OpenH264 ikilisi, indirme adresleri, derleyen kişinin klasör yolları ve lisans bildirimleri; `--self-test` bozulmuş kopyaların reddedildiğini gösterir.

Linux'tan farkları:

- **CPU H.264:** Windows'un kendi kodlayıcısı (`h264_mf`, Media Foundation). Cisco OpenH264 kullanılmaz, Ayarlar'da da görünmez. 46 pikselden kısa kenarı kabul etmediğinden daha küçük video tam katına büyütülür. Media Foundation içermeyen Windows "N" sürümlerinde Media Feature Pack gerekir; yoksa hata `needsMediaPack`.
- **FFmpeg yaması (yalnızca Windows):** `libavcodec/mf_utils.h` VT_BOOL değerini 1 olarak veriyor; Windows kodlayıcısı yalnızca `VARIANT_TRUE` (-1) kabul ettiğinden CABAC sessizce açılmıyordu. Betik düzeltir.
- **Ekran kartı:** önce NVENC, sonra kart üreticisinin adıyla Vulkan. VAAPI yok. Kart yuvası doluysa iş beklemeden CPU'da yapılır.
- **WebView2:** arayüz Windows'un WebView2 bileşenini kullanır (Windows 11'de hazır gelir). Yoksa kurulum programı onu Microsoft'tan indirir; kurulumun tek ağ adımı budur. Kurulumsuz ZIP indirmez.
- **Derleme bayrakları:** `cmake` paketi MSVC'de Release bayraklarını ezdiğinden Opus `/O2`'siz derleniyordu (çözme iki kat yavaş, çıktı aynı); paket betiği `CL` ile ekler. Kaynak yolları `--remap-path-prefix` ve `/d1trimfile` ile silinir.
- **Süreç ağacı:** `PR_SET_PDEATHSIG` yerine iş nesnesi (`crates/pf-convert/src/win.rs`): uygulama çökse de işçi ve `pf-ffmpeg` biter.
- **Denetim:** `.exe` Linux'ta çalıştırılamadığından derleme betiği yapılandırmaya ve içe aktarılan DLL'lere bakar; protokol, lisans ve kodlayıcı denetimi `check.ps1` içindedir.

## Açık işler

- glibc sürüm tabanı: yayın ikilisi (uygulama + `pf-ffmpeg` + `libmp3lame.so.0`) Ubuntu 22.04 (`glibc >= 2.35`) tabanlı ortamda derlenir (`scripts/release-docker.sh`).
- Bulanık test (bozuk video dosyaları): `pf-ffmpeg` işçi süreçten ayrı süreç olarak çalıştığı için çökme uygulamayı etkilemez.
- Karşılık gelen kaynak arşivi (`pathfinder-<sürüm>-corresponding-source.tar.gz`) `scripts/package-linux.sh` tarafından üretilir ve çevrimdışı (`PF_OFFLINE=1`) yeniden derlenebilir.
