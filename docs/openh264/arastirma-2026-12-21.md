# Cisco OpenH264 resmi binary araştırması (Pathfinder için)

Erişim tarihi: tüm kaynaklar için **2026-12-21**. Ölçümler bir Linux x86_64 makinede, geçici bir dizinde yapıldı.
Bu bir hukuki görüş değil. Teknik bulgular (1–9) ile hukuki belirsizlikler (10) ayrı tutuldu.

## Özet

- Son resmi sürüm **2.7.0**. GitHub "Latest" olarak işaretli, tag `v2.7.0` = commit `1bca62311e447fd9c39fc93de2c4b96cd5ce971c`, 2026-10-22'de yayımlandı.
- Önerilen sabitlenmiş (pinned) URL: **`https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2`**. Uygulama yalnızca HTTPS kullanmalı.
- Beklenen değerler:
  - sıkıştırılmış dosya: SHA-256 `44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980`, 628667 bayt
  - açılmış `.so`: SHA-256 `1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3`, 1701040 bayt
- SONAME `libopenh264.so.8`.
- Linux için GPG/.sig imzası **yok**. Bütünlük için şunlar var:
  - Cisco'nun aynı sunucuda yayımladığı `.signed.sha256.txt` (açılmış `.so` için)
  - Debian'ın paketinde sabitlediği bağımsız SHA-256 (sıkıştırılmış `.bz2` için)
  - Her ikisi de benim ölçtüğüm değerlerle eşleşiyor.

---

## 1. Son sürüm, URL'ler, HTTPS ve yönlendirme zinciri

**Sürüm ve URL'ler**
- Son sürüm v2.7.0, yayım tarihi 2026-10-22T07:49:55Z. Kaynak: https://github.com/cisco/openh264/releases ve API: https://api.github.com/repos/cisco/openh264/releases
- Release notunda Linux x86_64 için şu iki URL var:
  - `https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2`
  - `https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.signed.sha256.txt`
- v2.7.0 notu URL'leri ilk kez `https://` ile veriyor. 2.6.0, 2.5.1 ve 2.5.0 notları `http://` kullanıyordu. Kaynak: aynı release sayfası.
- Notta binary'lerin lisansı şöyle geçiyor: "These binary releases are distributed under this license: http://www.openh264.org/BINARY_LICENSE.txt". Aynı notta "All the binaries have been digitally signed." deniyor.

**Sürüm sıralaması**
- Yayım sırası: 2.5.0 (2024-11-08), 2.6.0 (2025-02-12), 2.5.1 (2025-03-12), 2.7.0 (2026-10-22).
- 2.5.1, 2.6.0'dan sonra çıkmış bir güvenlik bakım sürümü ("Fix decoder heap overflow vulnerability") ve SONAME 7 ile kalıyor.

**HTTPS ölçümü (`curl -sSIv` ve `openssl s_client`)**
- TLSv1.3 / TLS_AES_128_GCM_SHA256, sertifika doğrulaması başarılı.
- Sertifika:
  - Subject: `C=US, ST=California, L=San Jose, O=Cisco Systems Inc., CN=ciscobinarytest.openh264.org`
  - SAN: `DNS:ciscobinary.openh264.org, DNS:ciscobinarytest.openh264.org`. CN farklı, ama SAN eşleşiyor ve curl kabul ediyor.
  - Issuer: `C=US, O=IdenTrust, OU=TrustID Server, CN=TrustID Server CA O1`
  - Geçerlilik: 2026-11-17 – 2027-05-20
  - SHA-256 parmak izi: `F5:B8:B7:47:C2:54:3B:46:2F:ED:2A:AF:32:E6:27:A8:6B:AE:34:93:0B:84:48:DF:E0:74:84:5C:F0:58:E9:31`
  - Sertifika ~6 aylık. **Sertifika veya parmak izi pinlemesi yapmayın**, hash pinleyin.

**Yönlendirme zinciri (`curl -sSIL`)**
- **Yönlendirme yok.** Tek adımda `HTTP/2 200` dönüyor. Tek hop var ve o da HTTPS.
- Yanıt başlıkları:
  - `server: AmazonS3`, `via: ... cloudfront.net (CloudFront)`
  - `content-length: 628667`
  - `etag: "51353890b4efed08fa168f8217c60963"`. Bu, .bz2'nin MD5'i ile aynı.
  - `strict-transport-security: max-age=31536000`
- Not: `http://` adresi de **HTTPS'e yönlendirmeden** doğrudan `200 OK` ile dosyayı veriyor. HSTS yalnızca HTTPS yanıtında geliyor. Uygulama URL'yi `https://` ile sabitlemeli ve `--proto =https` eşdeğerini kullanmalı.

**Last-Modified gözlemi**
- 2.7.0 dosyaları da 2.6.0 dosyaları da `Last-Modified: Fri, 11 Dec 2026` gösteriyor.
- 2.6.0 .bz2'nin içeriği Debian'ın Şubat 2025'te sabitlediği hash ile birebir aynı (bkz. 2). Yani bu tarih içerik değişikliği değil, sunucu tarafında yeniden kopyalama gibi görünüyor. Nedenini Cisco açıklamıyor.

## 2. Bütünlük: hash'ler ve imzalar

**Cisco'nun yayımladıkları**
- v2.7.0'dan itibaren her dosya için `*.signed.sha256.txt` var. 2.6.0 ve öncesinde `*.signed.md5.txt` vardı.
- Bu dosyaların **URL'leri** GitHub release notunda listeleniyor, ama hash **değerleri** notta yok. Değerler yalnızca ciscobinary sunucusundaki txt dosyalarında. Kaynak: https://github.com/cisco/openh264/releases

**İndirilen hash dosyası**
- `https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.signed.sha256.txt` (106 bayt) içeriği:
  ```
  SHA256 (libopenh264-2.7.0-linux64.8.so) = 1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3
  ```
- Bu hash **açılmış .so** içindir, .bz2 için değildir.

**İmza durumu**
- `.sig` veya `.asc` dosyası **yok**. Denediğim adlar:
  - `….so.bz2.sig`, `….so.sig`, `….so.bz2.asc`
  - `….sha256.txt.asc`, `….sha256.txt.sig`
  - Hepsi S3'ten `403 AccessDenied` döndü. S3'te bu, nesnenin olmadığı anlamına gelir; listeleme de kapalı.
- Cisco'nun bu binary'ler için yayımladığı bir GPG anahtarı bulamadım: ne openh264.org'da ne GitHub README'de ne de RELEASES dosyasında.
- **GPG doğrulaması bu yüzden yapılamadı.** Doğrulanacak imza ve anahtar yok, ayrı bir GNUPGHOME açmak anlamsız kaldı.
- "digitally signed" ifadesi pratikte şu anlama geliyor:
  - **Windows DLL** Authenticode ile imzalı. İmzalayan `O=CISCO SYSTEMS, INC., CN=CISCO SYSTEMS, INC.`, ara CA `DigiCert Trusted G4 Code Signing RSA4096 SHA384 2021 CA1`. Bunu DLL'den çıkarıp `openssl pkcs7` ile okudum.
  - **Linux .so dosyasında gömülü imza yok.** Bölümler: `.note.gnu.build-id` dışında imza bölümü bulunmuyor.

**Ölçtüğüm değerler**

| Dosya | Boyut (bayt) | SHA-256 | MD5 |
|---|---|---|---|
| `libopenh264-2.7.0-linux64.8.so.bz2` | 628667 | `44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980` | `51353890b4efed08fa168f8217c60963` |
| `libopenh264-2.7.0-linux64.8.so` | 1701040 | `1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3` | `6e421cbde9df2dfe2fadf2098b19351d` |

**Bu hash'ler nasıl doğrulandı**
- **Açılmış .so SHA-256:** Cisco'nun `.signed.sha256.txt` dosyasıyla **eşleşiyor**. Ancak o dosya aynı sunucudan, imzasız geliyor. Sunucu ele geçirilirse ikisi birlikte değişebilir. Yani Cisco'dan geliyor ama bağımsız bir kanal değil. GitHub release notunda hash değeri olmadığı için GitHub ile çapraz kontrol mümkün değil.
- **Sıkıştırılmış .bz2 SHA-256:** Cisco bunun için hash yayımlamıyor. Ancak Debian `libopenh264-cisco8` paketi (2.7.0+dfsg-1, 2026-12-20) amd64 için tam olarak `44ad0dd2…4980` değerini sabitliyor. Kaynak: https://sources.debian.org/data/main/o/openh264/2.7.0+dfsg-1/debian/libopenh264-cisco8.postinst. Bu **bağımsız ama Cisco dışı** (Debian) bir onay.
- **Ek kontrol (2.6.0):**
  - 2.6.0 linux64 .bz2 SHA-256 = `27ab53323c110b76214c1c72222f459d17febbcd1e252136cadc292b0308d75b`. Debian 2.6.0+dfsg-2'nin (2025-02-27) sabitlediği değerle aynı. Kaynak: https://sources.debian.org/data/main/o/openh264/2.6.0+dfsg-2/debian/libopenh264-cisco8.postinst
  - Açılmış 2.6.0 .so'nun MD5'i (`1859c0aaf825429cbf36f1f496c5e08c`) Cisco'nun `.signed.md5.txt` dosyasıyla aynı.

**Öneri**
- Uygulamaya iki hash'i de gömün: .bz2 SHA-256 ve .so SHA-256.
- Sırayla şunları yapın:
  1. Yalnızca HTTPS ile indirin.
  2. .bz2 hash'ini doğrulayın.
  3. Dosyayı açın.
  4. .so hash'ini doğrulayın.
  5. Ancak bundan sonra yükleyin.
- Sunucudaki txt'yi çalışma anında güven kaynağı olarak kullanmayın, yalnızca bilgi amaçlı alın.

## 3. Sıkıştırma ve boyutlar

- Biçim: bzip2 (`file`: "bzip2 compressed data, block size = 900k"). `bzip2 -tv` sonucu "ok".
- Sıkıştırılmış: **628667 bayt**. Açılmış: **1701040 bayt**.
- Rust tarafında açmak için `bzip2` crate'i gerekir.

## 4. `.so` incelemesi (`file`, `readelf`, `nm`)

**Mimari ve derleme**
- `ELF 64-bit LSB shared object, x86-64, version 1 (SYSV)`, OS/ABI UNIX - System V.
- BuildID `400b93ae209959d49a474c83f789f98e2c3f6a9f`, "not stripped".
- `.comment`: `GCC: (Ubuntu 7.5.0-3ubuntu1~18.04) 7.5.0`. Ubuntu 18.04 ortamında derlenmiş.
- Gömülü kısa commit dizgisi `1bca623`. Bu, `v2.7.0` tag commit'iyle eşleşiyor (bkz. 5).

**Dinamik bölüm (`readelf -d`)**
- **SONAME:** `libopenh264.so.8`
- **NEEDED:** `libpthread.so.0`, `libstdc++.so.6`, `libm.so.6`, `libgcc_s.so.1`, `libc.so.6`
- RPATH/RUNPATH yok.

**Gerekli sembol sürümleri (`readelf -V`)**
- En yüksek GLIBC: **GLIBC_2.27**. Bunu gerektiren sembol `logf@GLIBC_2.27`. Diğerleri: 2.2.5, 2.3.2, 2.3.4, 2.4, 2.6, 2.14.
- En yüksek GLIBCXX: **GLIBCXX_3.4**, yani taban sürüm.
- CXXABI: 1.3, 1.3.8, **1.3.9**. GCC_3.0.

**Sistem libstdc++ gerekiyor mu**
- **Evet.** `libstdc++.so.6` ve `libgcc_s.so.1` sistemden yüklenir.
- Gereksinimler çok eski (GLIBCXX_3.4, CXXABI_1.3.9 ≈ GCC 5+). Pratikte 2018 sonrası her glibc/libstdc++ dağıtımında çalışmalı.
- Bu bir çıkarım; araştırma sırasında çalıştırma testi yapılmadı (dlopen ve kodlama testleri sonradan `docs/OPENH264-ARCHITECTURE.md` §3.1’de).

**Dışa aktarılan semboller (`nm -D --defined-only`)**
- 1860 tanımlı dinamik sembol var. Kütüphane "not stripped" olduğu için çok sayıda iç sembol de görünür.
- Public C API'nin tamamı mevcut:
  ```
  WelsCreateSVCEncoder   T 0x090560
  WelsDestroySVCEncoder  T 0x0905d0
  WelsGetCodecVersion    T 0x090670
  WelsGetCodecVersionEx  T 0x0906c0
  WelsCreateDecoder      T 0x0fb6e0
  WelsDestroyDecoder     T 0x0fb760
  WelsGetDecoderCapability T 0x0fb690
  ```

## 5. Kaynak, başlık dosyası ve ABI eşleşmesi

**Tag eşleşmesi**
- Doğru tag: **`v2.7.0`**, commit `1bca62311e447fd9c39fc93de2c4b96cd5ce971c` ("update openh264v2.7.0 version and release note (#4050)").
- Binary'deki `1bca623` dizgisi bu commit'le eşleşiyor. Kaynak: https://api.github.com/repos/cisco/openh264/commits/v2.7.0
- `codec/api/wels/codec_ver.h` @v2.7.0: `{2, 7, 0, 2610}`, `"OpenH264 version:2.7.0.2610"`. Kaynak: https://raw.githubusercontent.com/cisco/openh264/v2.7.0/codec/api/wels/codec_ver.h

**C API bildirimleri**
- `codec/api/wels/codec_api.h` @v2.7.0 şunları bildiriyor:
  - `int WelsCreateSVCEncoder(ISVCEncoder**)` (satır 545)
  - `void WelsDestroySVCEncoder(ISVCEncoder*)` (552)
  - `int WelsGetDecoderCapability(...)` (559)
  - `long WelsCreateDecoder(ISVCDecoder**)` (566)
  - `void WelsDestroyDecoder(ISVCDecoder*)` (573)
  - `OpenH264Version WelsGetCodecVersion(void)` (581)
  - `void WelsGetCodecVersionEx(OpenH264Version*)` (586)
- `openh264.def` (Windows export listesi) bu 6 fonksiyonu listeliyor.
- Kaynaklar: https://raw.githubusercontent.com/cisco/openh264/v2.7.0/codec/api/wels/codec_api.h ve https://raw.githubusercontent.com/cisco/openh264/v2.7.0/openh264.def

**SONAME geçmişi**

Makefile `SHAREDLIB_MAJORVERSION`, ilgili tag'ler: https://raw.githubusercontent.com/cisco/openh264/<tag>/Makefile

| Sürüm | Makefile SONAME | meson `major_version` | Cisco binary adı |
|---|---|---|---|
| 2.4.1 | 7 | 7 | `…linux64.7.so` |
| 2.5.0 | 7 | 7 | `…linux64.7.so` |
| 2.5.1 | 7 | 7 | `…linux64.7.so` |
| 2.6.0 | **8** | 7 (hata; 2.7.0'da düzeltildi, PR #3860 "Update shared lib version for meson") | `…linux64.8.so` |
| 2.7.0 | 8 | 8 | `…linux64.8.so` |

**ABI kırılması: 2.5 → 2.6**
- 2.6.0'da public struct düzeni değişti. Diff: https://api.github.com/repos/cisco/openh264/compare/2.5.1...v2.6.0
- `codec_app_def.h` içindeki değişiklikler:
  - `SEncParamExt` sonuna `bool bPsnrY, bPsnrU, bPsnrV` eklendi.
  - `SLayerBSInfo` sonuna `float rPsnr[3]` eklendi.
  - `SSourcePicture` sonuna `bool bPsnrY, bPsnrU, bPsnrV` eklendi.
- Bu yüzden SONAME 7'den 8'e çıktı. Debian changelog da bunu "Rename binary pkgs because of SO bump" diye kaydediyor. Kaynak: https://sources.debian.org/data/main/o/openh264/2.7.0+dfsg-1/debian/changelog

**2.6 → 2.7**
- `codec/api/` altında yalnızca `codec_ver.h` değişti. `codec_api.h` ve `codec_app_def.h` aynı kaldı, SONAME 8 olarak sürdü.
- Diff: https://api.github.com/repos/cisco/openh264/compare/v2.6.0...v2.7.0
- Sonuç: 2.6 başlıklarıyla derlenmiş kod 2.7 binary'siyle ABI uyumlu olmalı. 2.5 veya öncesi başlıklarıyla derlenmiş kod **uyumlu değil**.

**2.7.0 Cisco binary'si yayımlandı mı**
- **Evet.** Linux, Windows, macOS, Android ve iOS için var (bkz. release notu).

**FFmpeg entegrasyonu için önemli teknik not**
- FFmpeg'in `libopenh264enc.c` ve `libopenh264dec.c` dosyaları `wels/codec_api.h` başlığını derleme anında içeriyor. `WelsCreateSVCEncoder` ve `WelsCreateDecoder` fonksiyonlarını doğrudan çağırıyorlar; `dlopen` kullanmıyorlar.
- `configure` şu kontrolü yapıyor: `require_pkg_config libopenh264 "openh264 >= 1.3.0" wels/codec_api.h WelsGetCodecVersion`.
- Kaynaklar: https://raw.githubusercontent.com/FFmpeg/FFmpeg/master/libavcodec/libopenh264enc.c ve https://raw.githubusercontent.com/FFmpeg/FFmpeg/master/configure (satır 7403)
- Sonuç olarak `--enable-libopenh264` ile derlenen libavcodec, `libopenh264.so.8` için bir **NEEDED** girdisi taşır. Kütüphane yoksa libavcodec veya ffmpeg hiç yüklenmez.
- Paketler OpenH264 içermeyeceği için bunlardan birine ihtiyaç var:
  - Ayrı bir ffmpeg/libavcodec varyantı.
  - freedesktop "noopenh264" tarzı bir stub kütüphane. Bu benim teknik değerlendirmem; doğrulanmış bir proje kaydı değil.
  - FFmpeg'in 2.6+ (SONAME 8) başlıklarıyla derlenmesi şart.

## 6. BINARY_LICENSE.txt

Kaynak: https://www.openh264.org/BINARY_LICENSE.txt (4612 bayt, sürüm etiketi "v1.0").

**Yapısı**
1. **BSD (2 maddeli) lisans.** "Cisco provides this program under the terms of the BSD license." İki madde var:
   - kaynak dağıtımında telif bildirimi korunur
   - binary dağıtımında telif bildirimi, koşullar ve sorumluluk reddi belgelerde yeniden üretilir
   - Telif satırı: "Copyright © 2014 Cisco Systems, Inc."
2. **Patent lisansı, koşullu.** "Additionally, this binary is licensed under Cisco's AVC/H.264 Patent Portfolio License from MPEG LA, at no cost to you, provided that the requirements and conditions shown below in the AVC/H.264 Patent Portfolio sections are met."
3. **Alternatif yol.** "As with all AVC/H.264 codecs, you may also obtain your own patent license from MPEG LA or from the individual patent owners, or proceed at your own risk. Your rights from Cisco under the BSD license are not affected by this choice."
4. **AVC Patent Portfolio License Notice.** Büyük harfli metin:
   - "THIS PRODUCT IS LICENSED UNDER THE AVC PATENT PORTFOLIO LICENSE FOR THE PERSONAL USE OF A CONSUMER OR OTHER USES IN WHICH IT DOES NOT RECEIVE REMUNERATION TO (i) ENCODE VIDEO IN COMPLIANCE WITH THE AVC STANDARD ("AVC VIDEO") AND/OR (ii) DECODE AVC VIDEO THAT WAS ENCODED BY A CONSUMER ENGAGED IN A PERSONAL ACTIVITY AND/OR WAS OBTAINED FROM A VIDEO PROVIDER LICENSED TO PROVIDE AVC VIDEO. NO LICENSE IS GRANTED OR SHALL BE IMPLIED FOR ANY OTHER USE. ADDITIONAL INFORMATION MAY BE OBTAINED FROM MPEG LA, L.L.C. SEE HTTP://WWW.MPEGLA.COM"
   - Ardından: "content providers and broadcasters using AVC/H.264 in their service may be required to obtain a separate use license from MPEG LA…"
5. **Patent Portfolio License Conditions.** Tam metin:
   > "In addition, the Cisco-provided binary of this Software is licensed under Cisco's license from MPEG LA only if the following conditions are met:
   > 1. The Cisco-provided binary is separately downloaded to an end user's device, and not integrated into or combined with third party software prior to being downloaded to the end user's device;
   > 2. The end user must have the ability to control (e.g., to enable, disable, or re-enable) the use of the Cisco-provided binary;
   > 3. Third party software, in the location where end users can control the use of the Cisco-provided binary, must display the following text:
   >        "OpenH264 Video Codec provided by Cisco Systems, Inc."
   > 4. Any third-party software that makes use of the Cisco-provided binary must reproduce all of the above text, as well as this last condition, in the EULA and/or in another location where licensing information is to be presented to the end user."

**İstenen başlıklara göre**
- **Zorunlu atıf metni (birebir):** `OpenH264 Video Codec provided by Cisco Systems, Inc.`
  - Nerede görünmeli: kullanıcının binary'yi açıp kapattığı yerde (madde 3).
  - Ayrıca lisans metninin tamamı, "all of the above text" ve 4. maddenin kendisi, EULA'da veya lisans bilgisinin sunulduğu yerde yeniden üretilmeli (madde 4).
- **Son kullanıcının ayrıca indirmesi:** madde 1, yukarıda birebir alıntılandı.
- **Etkinleştirme/devre dışı bırakma kontrolü:** madde 2, yukarıda birebir alıntılandı.
- **Yeniden dağıtmama:** Lisansta "do not redistribute" diye ayrı bir cümle **yok**.
  - Etki madde 1'den geliyor: binary "separately downloaded" olmalı ve indirilmeden önce üçüncü taraf yazılımla "not integrated into or combined" olmalı.
  - BSD kısmı yeniden dağıtıma izin veriyor; patent lisansı ise yalnızca bu koşullar sağlanırsa geçerli.
- **Binary'nin değiştirilmemesi:** Lisansta "must not be modified" diye açık bir cümle **yok**.
  - Patent lisansı yalnızca "the Cisco-provided binary" için veriliyor. BSD ise değişikliğe izin veriyor ("with or without modification").
  - Değiştirilmiş bir dosyanın hâlâ "Cisco-provided binary" sayılıp sayılmayacağı yorum meselesi; bkz. 10.
- **Lisansın gösterilmesi:** madde 4 yukarıda. FAQ'ya göre EULA yoksa "description," "about" veya "licenses" bölümünde ya da dosyasında gösterilebilir (bkz. 7).
- **Ticari ve ücretsiz dağıtım:** BINARY_LICENSE.txt'de ticari/ücretsiz ayrımı **yok**.
  - Patent bildirimi kapsamı tüketicinin kişisel kullanımı veya "OTHER USES IN WHICH IT DOES NOT RECEIVE REMUNERATION" ile sınırlıyor; başka kullanımlar için "NO LICENSE IS GRANTED".
  - FAQ, ticari ürünlerin de binary modülü kullanabileceğini söylüyor (bkz. 7).
- **Uygulama binary'yi paketlerse:** Lisans sonucu açıkça yazmıyor.
  - Madde 1 karşılanmamış olur, dolayısıyla "licensed under Cisco's license from MPEG LA only if…" koşulu düşer: Cisco'nun patent lisansı uygulanmaz. BSD hakları ise etkilenmez ("Your rights from Cisco under the BSD license are not affected").
  - FAQ: "products or projects that utilize it must download it at the time the product or project is installed on the user's computer or device".

## 7. FAQ'da Cisco ne diyor

Kaynak: https://www.openh264.org/faq.html

**(a) Uygulamanın binary'yi çalışma anında, kullanıcı isteğiyle indirmesi**
- İlgili cümle: "Cisco is only covering the licensing fees for its own binary module, and products or projects that utilize it must download it at the time the product or project is installed on the user's computer or device."
- FAQ yalnızca **kurulum anını** anıyor. Sonradan, kullanıcı isteğiyle indirme açıkça ele alınmıyor.
- Lisans metni (madde 1) zaman belirtmiyor, yalnızca "separately downloaded to an end user's device" diyor.
- Firefox bu modeli kullanıyor: modülü kurulumdan sonra, ayrı bir eklenti olarak indiriyor (bkz. "Diğer projeler").
- Kurulumdan sonra isteğe bağlı indirmenin "installed" koşulunu karşılayıp karşılamadığı: **hukuki belirsizlik**, bkz. 10.
- iOS sorusundaki gerekçe aynı modeli doğruluyor: "iOS does not allow for applications to fetch and install modules from the Internet once that application has been installed on the device."
- Bağlantı nasıl kurulur sorusuna cevap: "Please reference the RELEASES file … or the release list in the github repository at https://github.com/cisco/openh264/releases."

**(b) Paketleme ve yeniden dağıtım**
- "In order for Cisco to be responsible for the MPEG LA licensing royalties for the module, Cisco must provide the packaging and distribution of this code in a binary module format (think of it like a plug-in…), in addition to several other constraints."
- "a team can choose to use the source code, in which case the team is responsible for paying all applicable license fees, or the team can use the binary module distributed by Cisco, in which case Cisco will cover the MPEG LA licensing fees."
- Kendi derlemesini dağıtan için: "No. Cisco is only covering the licensing fees for its own binary module…"

**(c) Kapsam yalnızca bu binary mi**
- "We are only covering the royalties that would apply to the binary module under MPEG LA's AVC/H.264 patent pool."
- "Cisco will not be liable for any licensing fees incurred by other parties."
- Kapsam yalnızca Cisco'nun binary modülü. FFmpeg'in kendi h264 decoder'ı veya donanım kodlayıcılar **anılmıyor ve kapsanmıyor**; metin buna açıkça izin vermiyor.
- Cisco başka patent sahipleri için garanti de vermiyor: "Cisco is providing no such guarantee."

**(d) Kullanıcının devre dışı bırakabilmesi**
- FAQ'da ayrı bir soru yok. Koşul lisansın 2. maddesinde.
- EULA olmayan uygulamalar için FAQ: "In the same location where any other licensing information is to be presented to the user. Some examples include in a "description," "about" or "licenses" section or file."

**(e) Sürüm güncellemeleri ve eski sürümler**
- "Initially, all back revisions of the binary will be available for download. Any exceptions or changes to that plan in the future will be vetted with the community and governance board."
- Sürüm bazında güncelleme zorunluluğu yok.
- Uygulama tarafı:
  - Pinlenen sürüm (2.7.0) sunucuda kalmaya devam etmeli; 1.0.0'a kadar eski dosyalar RELEASES'ta listeli.
  - Güvenlik düzeltmeleri (örn. 2.5.1 CVE, 2.7.0'daki çok sayıda decoder sağlamlaştırması) için uygulamanın pinlediği sürümü kendisi güncellemesi gerekir.

**Ek: build güvenilirliği**
- FAQ: "In the meantime, Mozilla has built the binaries used by Firefox and Cisco has built binaries for general application use."
- Tekrar üretilebilir (reproducible) build henüz yok; yalnızca hedef olarak anılıyor (issue #893).

## 8. ffmpeg.org/legal.html

Kaynak: https://ffmpeg.org/legal.html

- Sayfada **libopenh264 veya OpenH264 hiç geçmiyor.**
- Lisans: "FFmpeg is licensed under the GNU Lesser General Public License (LGPL) version 2.1 or later. However, FFmpeg incorporates several optional parts … covered by the GNU General Public License (GPL)… If those parts get used the GPL applies to all of FFmpeg."
- LGPL kontrol listesinden ilgili maddeler:
  - "Compile FFmpeg without "--enable-gpl" and without "--enable-nonfree"."
  - "Use dynamic linking (on windows, this means linking to dlls)…"
  - "Distribute the source code of FFmpeg…"
  - "Make sure the source code corresponds exactly to the library binaries you are distributing."
  - "Explain how you compiled FFmpeg, for example the configure line…"
  - "Mention "This software uses libraries from the FFmpeg project under the LGPLv2.1" in your program "about box"."
  - "Go through all the items again for any LGPL external library you compiled into FFmpeg"
  - "Make sure your program is not using any GPL libraries (notably libx264)."
  - Not: OpenH264 BSD lisanslı. FFmpeg configure içinde `--enable-gpl` veya `--enable-nonfree` gerektirmiyor; dış kütüphane listesinde yer alıyor (configure satır 261: "enable H.264 encoding via OpenH264").
- Patentler (Patent Mini-FAQ):
  - "We do not know, we are not lawyers so we are not qualified to answer this."
  - "whether you are safe or not depends on where you live and how judges interpret the law in your jurisdiction."
  - "There have been cases where companies have used FFmpeg in their products. These companies found out that once you start trying to make money from patented technologies, the owners of the patents will come after their licensing fees. Notably, MPEG LA is vigilant and diligent about collecting…"
- FFmpeg patent sorumluluğunu üstlenmiyor ve bunu kullanıcıya/dağıtıcıya bırakıyor. Sayfa "this is not legal advice" diyor.

## 9. Windows x64 DLL

**URL adlandırması**
- Kaynak: https://github.com/cisco/openh264/releases
- x64: `https://ciscobinary.openh264.org/openh264-2.7.0-win64.dll.bz2` ve `…/openh264-2.7.0-win64.dll.signed.sha256.txt`
- Diğer Windows dosyaları:
  - `openh264-2.7.0-win32.dll.bz2`
  - `openh264-2.7.0-win-arm64.dll.bz2`
- Linux'tan farklı olarak `lib` öneki ve SONAME numarası yok. Biçim: `openh264-X.Y.Z-win64.dll.bz2`.

**Ölçümler (indirip inceledim)**
- .bz2: 456237 bayt, SHA-256 `7073fda55e904ac515f787d9728c4bcf9965ec7c91c9f84eae3f260ef9b9b37c`
- .dll: 975352 bayt, SHA-256 `0ef5e7f3b38753b15c13afa0418d4d7805fa228e6adfd3e425bbf758cff1c288`. Cisco'nun `.signed.sha256.txt` dosyasıyla **eşleşiyor**.
- `PE32+ executable … (DLL), x86-64`.
- Yalnızca `KERNEL32.dll` import ediyor; CRT statik.
- Exports: `WelsCreateDecoder, WelsCreateSVCEncoder, WelsDestroyDecoder, WelsDestroySVCEncoder, WelsGetCodecVersion, WelsGetCodecVersionEx`.
- **Authenticode imzalı:**
  - Security Directory 0x23f8 bayt.
  - İmzalayan `O=CISCO SYSTEMS, INC., CN=CISCO SYSTEMS, INC.` (EV, Delaware 3704171), issuer `DigiCert Trusted G4 Code Signing RSA4096 SHA384 2021 CA1`.
  - İmzalama sertifikası geçerliliği 2024-01-26 – 2027-01-25. Zaman damgası mevcut.
  - İmzayı **WinVerifyTrust ile doğrulamadım.** Yalnızca sertifika zincirini okudum; Windows'ta `signtool verify` / WinVerifyTrust ile doğrulanmalı.

## Diğer projeler (yalnızca destekleyici kanıt)

**Debian `libopenh264-cisco8`**
- 2.7.0+dfsg-1. Paket kendisi boş.
- Açıklama: "In order to comply with the AVC/H.264 Patent Portfolio License Conditions, this package downloads the suitable binary…"
- postinst betiği:
  - `http://ciscobinary.openh264.org/libopenh264-${VER}-linux64.8.so.bz2` adresinden indiriyor.
  - Gömülü SHA-256 ile `sha256sum -c` doğruluyor.
  - Dosyayı `/usr/lib/x86_64-linux-gnu/libopenh264.so.8` olarak yazıyor.
- Debian HTTP kullanıyor ama hash pinliyor. Bu, Pathfinder için de makul bir model; Pathfinder ayrıca HTTPS kullanmalı.
- Kaynaklar: https://packages.debian.org/sid/libopenh264-cisco8 ve https://sources.debian.org/data/main/o/openh264/2.7.0+dfsg-1/debian/libopenh264-cisco8.postinst

**Firefox**
- about:addons metinleri:
  - `plugins-openh264-name = OpenH264 Video Codec provided by Cisco Systems, Inc.`
  - `plugins-openh264-description = This plugin is automatically installed by Mozilla to comply with the WebRTC specification…`
- Firefox eklentiyi ayrı indiriyor ve kullanıcıya Eklentiler sayfasından kontrol imkânı veriyor.
- Firefox'un kullandığı binary'yi ise Mozilla derliyor (bkz. FAQ).
- Kaynaklar: https://raw.githubusercontent.com/mozilla-firefox/firefox/main/toolkit/locales/en-US/toolkit/about/aboutAddons.ftl (satır 480–481) ve https://wiki.mozilla.org/Media/openh264

**Doğrulayamadıklarım**
- Fedora: docs.fedoraproject.org sayfası bot korumasına (Anubis) takıldı, okunamadı.
- OBS ve Shotcut kontrol edilmedi.
- Bu projeler hakkında bir iddiada bulunmuyorum.

## 10. Hukuki olarak belirsiz noktalar (avukata sorulmalı)

Bunlar teknik gerçek değil, yorum gerektiren konular:

1. **"Download at the time the product … is installed"** (FAQ) ile kurulumdan sonra, kullanıcı isteğiyle uygulama içinden indirme arasındaki fark. Lisansın 1. maddesi zaman belirtmiyor, FAQ kurulum anını anıyor.
2. **Uygulamanın indirmeyi kendisinin yapması** (URL sabit, hash doğrulamalı), madde 1'deki "not integrated into or combined with third party software prior to being downloaded" koşulunu karşılıyor mu? İndirmeden sonra FFmpeg süreci içinde dinamik yüklenmesi sorun mu?
3. **Kapsam:** Cisco'nun patent lisansı yalnızca bu binary'deki encoder/decoder'ı kapsıyor (FAQ: "only covering the royalties that would apply to the binary module"). Şunların **kapsam dışı** olduğu varsayılmalı:
   - FFmpeg'in yerleşik h264 decoder'ı
   - h264 parser
   - donanım kodlayıcılar (VAAPI, NVENC vb.)
   - MP4 muxing
   Bunların patent durumu ayrı bir değerlendirme gerektiriyor.
4. **"PERSONAL USE OF A CONSUMER OR OTHER USES IN WHICH IT DOES NOT RECEIVE REMUNERATION"** sınırı: kullanıcı Pathfinder ile ticari iş (ücretli video üretimi) yaparsa ne olur?
5. **Değişiklik:** Binary'nin yeniden adlandırılması (örn. `libopenh264.so.8` olarak kaydetmek), `patchelf` vb. ile değiştirilmesi "Cisco-provided binary" niteliğini bozar mı? Öneri: dosyayı byte-byte değiştirmeden saklamak; yalnızca bz2 açmak ve dosya adı vermek.
6. **Atıf ve EULA yerleşimi:** Madde 3'teki metnin tam olarak "kontrol yeri"nde (ayarlar anahtarı) gösterilmesi, madde 4'teki tam metnin "About/Licenses" ekranında ve dağıtılan lisans dosyasında yeterli olup olmadığı.
7. **Patent havuzu değişikliği:** MPEG LA'nın Via LA'ya devri sonrası Cisco lisansının sürekliliği ve ülkeye göre geçerliliği. Türkiye ve AB'de yazılım patentlerinin durumu. Cisco veya FFmpeg sayfaları bu konuda bir şey söylemiyor; lisans metni hâlâ "MPEG LA" diyor.
8. **FFmpeg tarafı:** LGPL FFmpeg'in `--enable-libopenh264` ile derlenip dağıtılması (OpenH264'ün kendisi dağıtılmadan) LGPL açısından ek yükümlülük doğurur mu? Teknik olarak BSD uyumlu ve `nonfree` gerekmiyor, ama doğrulama hukukçunun işi.
9. **Teknik/hukuki ara durum:** Linux binary'sinin kriptografik imzası yok. Sunucu ele geçirilirse sorumluluk dağılımı belirsiz. Hash pinleme teknik riski azaltır ama hukuki bir konu değildir.

---

## Önerilen sabit değerler (Linux x86_64)

```
URL      = https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2
BZ2_SIZE = 628667
BZ2_SHA256 = 44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980   (Debian 2.7.0+dfsg-1 ile bağımsız onaylı)
SO_SIZE  = 1701040
SO_SHA256  = 1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3   (Cisco .signed.sha256.txt ile eşleşir)
SONAME   = libopenh264.so.8   (FFmpeg 2.6+ başlıklarıyla derlenmeli)
Kaynak tag = v2.7.0 (1bca62311e447fd9c39fc93de2c4b96cd5ce971c)
Gösterilecek metin = "OpenH264 Video Codec provided by Cisco Systems, Inc."
```

## Bu dizindeki dosyalar

`<geçici dizin>/` (mod 700). Hiçbir yere kopyalanmadı.

**Cisco binary'leri**
- `libopenh264-2.7.0-linux64.8.so.bz2`, `libopenh264-2.7.0-linux64.8.so` (açılmış), `libopenh264-2.7.0-linux64.8.so.signed.sha256.txt`
- `openh264-2.7.0-win64.dll.bz2`, `openh264-2.7.0-win64.dll`, `openh264-2.7.0-win64.dll.signed.sha256.txt`, `win64-authenticode.p7b` (DLL'den çıkarılan imza bloğu)
- `libopenh264-2.6.0-linux64.8.so.bz2`, `libopenh264-2.6.0-linux64.8.so.signed.md5.txt`, `libopenh264-2.5.1-linux64.7.so.signed.md5.txt`

**Sayfa kopyaları**
- `BINARY_LICENSE.txt`, `faq.html`, `index.html`, `pages.txt`, `ffmpeg-legal.html`, `ffmpeg-legal.txt`, `README.md`, `RELEASES`, `releases.json`, `cmp1.json`, `cmp2.json`, `ext/deb-postinst.txt`
