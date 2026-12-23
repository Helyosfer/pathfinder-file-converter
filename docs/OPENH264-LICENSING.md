# OpenH264 ve H.264: lisans ve patent değerlendirmesi

Bu belge teknik bir değerlendirmedir, **hukuki görüş değildir**. Kaynaklara 2026-12-21'de erişildi. Ham araştırma ve ölçümler: `docs/openh264/arastirma-2026-12-21.md`. Uygulama: `docs/OPENH264-ARCHITECTURE.md`.

Her madde üç sınıftan biriyle işaretli:
- **[TAMAM]**: teknik olarak tamamlandı;
- **[DEĞERLENDİRME]**: ek (hukuki) değerlendirme gerekiyor;
- **[ENGEL]**: yayını engelliyor.

## 1. Resmi kaynaklar

| Kaynak | Adres |
|---|---|
| Cisco ikili lisansı (v1.0) | https://www.openh264.org/BINARY_LICENSE.txt |
| SSS | https://www.openh264.org/faq.html |
| Kaynak ve sürümler | https://github.com/cisco/openh264 , https://github.com/cisco/openh264/releases (v2.7.0, 2026-10-22) |
| Resmi ikili (Linux x86_64) | https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2 |
| Bağımsız hash teyidi | Debian `libopenh264-cisco8` 2.7.0+dfsg-1 postinst |
| FFmpeg hukuk sayfası | https://ffmpeg.org/legal.html |

## 2. Dört ayrı şey

1. **OpenH264 kaynak kodu:** BSD-2-Clause. Kaynaktan derlenen ikili yalnızca BSD haklarını taşır; **Cisco'nun patent lisansını taşımaz** (SSS: "Cisco is only covering the licensing fees for its own binary module").
2. **Cisco'nun dağıttığı ikili:** BSD-2-Clause, ek olarak Cisco'nun MPEG LA AVC/H.264 patent portföyü lisansı. Patent lisansı aşağıdaki dört koşul sağlanırsa geçerlidir.
3. **H.264 patent kapsamı:** Cisco yalnızca kendi ikili modülünün MPEG LA havuzundaki telif ücretlerini üstlenir. Diğer patent sahipleri ve başka H.264 uygulamaları için güvence yoktur.
4. **FFmpeg'in LGPL yükümlülükleri:** pf-ffmpeg `--disable-gpl --disable-nonfree` ile LGPL-2.1+ yapılandırılmıştır. Ayrı bir alt süreç olarak çalışır; kaynak arşivi ve yapılandırma satırı karşılık kaynak paketinde yer alır.

## 3. Cisco ikili lisansının koşulları ve uygulama

| # | Koşul (özgün metin özeti) | Pathfinder'da | Sınıf |
|---|---|---|---|
| 1 | İkili son kullanıcının cihazına **ayrıca indirilir**, indirilmeden önce üçüncü taraf yazılımla birleştirilmez | Paketlerde OpenH264 kodu da Cisco ikilisi de yok (paket doğrulaması denetler). İkiliyi kullanıcı Ayarlar'dan, kendi isteğiyle, doğrudan `ciscobinary.openh264.org`'dan indirir; baytlar değiştirilmeden saklanır ve yüklenir | [TAMAM] teknik; yorumu [DEĞERLENDİRME] (bkz. §6.1–6.2) |
| 2 | Son kullanıcı ikilinin kullanımını **açıp kapatabilmeli, yeniden açabilmeli** | Ayarlar'da Açık/Kapalı anahtarı; tercih kalıcı, kendiliğinden açılmaz; kaldırma da var | [TAMAM] |
| 3 | Kullanıcının denetim yaptığı yerde şu metin gösterilmeli: "OpenH264 Video Codec provided by Cisco Systems, Inc." | Anahtarın yanında, İngilizce özgün biçimiyle, iki dilde de aynen | [TAMAM] |
| 4 | Lisans metninin tamamı ve bu koşul, EULA'da ya da lisans bilgisinin sunulduğu yerde yer almalı | "Lisans bilgileri" penceresi ve Hakkında → Lisanslar altında BINARY_LICENSE tam metni | [TAMAM] |

Lisansta açık bir "yeniden dağıtmayın" cümlesi yok. Yine de koşul 1, ikilinin bizim kanallarımızdan (sürüm sayfaları, bulut depoları, kendi sunucularımız, aynalar) dağıtılmasını patent kapsamı dışında bırakır. Bu yüzden ikili hiçbir kanalımızdan dağıtılmaz, testlerde de depoya konmaz. [TAMAM]

AVC bildirimi: Lisans yalnızca kişisel kullanım ya da ücret alınmayan kullanım için verilir ("PERSONAL USE OF A CONSUMER OR OTHER USES IN WHICH IT DOES NOT RECEIVE REMUNERATION"). Bu metin tam lisansla birlikte gösterilir. Ticari kullanım ayrıca değerlendirilmelidir. [DEĞERLENDİRME]

## 4. OpenH264 dışında kalan H.264 ve diğer kodlayıcılar

Cisco'nun kapsamı yalnızca kendi ikili modülünün H.264 kodlama ve çözme işlevlerini kapsar. Aşağıdakiler bu kapsamın **dışındadır**:

| Bileşen | Ne zaman çalışır | Sınıf |
|---|---|---|
| FFmpeg'in yerleşik `h264` çözücüsü ve ayrıştırıcısı (pf-ffmpeg içinde, LGPL) | H.264 kaynaktan yeniden kodlamada (MP4 → WebM/GIF/MP4/AVI, HDR → SDR), küçük resimlerde (ilk kare), GPU kodlamasında da kaynak çözülürken. Akış kopyasında yalnızca ayrıştırıcı ve bitstream süzgeci çalışır, çözme yok. Videodan ses çıkarmada video akışı eşlenmez ve çözülmez | [DEĞERLENDİRME] |
| Donanım H.264 kodlayıcıları (NVENC, VAAPI, Vulkan) | Ekran kartıyla hızlandırma açıkken. Kodlama donanım ve sürücü üreticisinin kodundadır; FFmpeg yalnızca API çağırır | [DEĞERLENDİRME] |
| HEVC çözücü (`hevc`) | HEVC kaynak yeniden kodlanırken ve küçük resimde | [DEĞERLENDİRME] |
| AAC kodlayıcı/çözücü (FFmpeg yerel), MP3 (LAME, ayrı paylaşımlı kütüphane), AC-3 | MP4/M4A ses, MP3, AVI ses | [DEĞERLENDİRME] |
| MP4/MOV kapları (muxing) | MP4/MOV yazarken | [DEĞERLENDİRME] |
| VP9, AV1 (dav1d), Opus, Vorbis, FLAC | Telifsiz kabul edilen biçimler | Bilgi |

Bu maddelerin hiçbiri bu görevle yeni ortaya çıkmadı; v0.1.0 RC'lerde de vardı. OpenH264 düzenlemesi bunları **çözmez**.

Seçenekler (sahibinin kararı):
- **(a)** Olduğu gibi yayınlamak. Pek çok açık kaynak projenin yaptığı gibi FFmpeg LGPL yapılandırmasıyla; patent değerlendirmesi dağıtıcının ve kullanıcının bölgesine kalır.
- **(b)** Yerleşik H.264/HEVC çözücüleri de kapatıp yalnızca Cisco ikilisinin çözücüsünü kullanmak. Bu, HEVC desteğini tümüyle, H.264'te de B-kareli High profil uyumluluğunun bir kısmını kaybettirir. OpenH264 çözücüsü daha dar bir alt kümeyi destekler; ölçülmedi.
- **(c)** Hukuki görüş almak.

**Sahibinin kararı (2026-12-21): seçenek (a).**
- Pathfinder ticari olmayan, ücretsiz ve açık kaynaklı bir projedir; ticarileştirme planı yoktur.
- Kullanılabilirlik öncelikli olduğundan FFmpeg'in yerleşik çözücüleri (H.264, HEVC …), donanım kodlayıcıları ve AAC olduğu gibi kalır.
- OpenH264 CPU kodlayıcısı yalnızca Cisco'nun resmi ikilisiyle, isteğe bağlı bileşen olarak kullanılır.
- Bir patent sahibi ya da lisanslayıcı itiraz ederse ilgili biçim ya da bileşen kaldırılır.
- Proje ticarileşirse bu karar ve §6'daki sorular yeniden değerlendirilir.

## 5. Kullanıcıya gösterilen metinler

- **Anahtarın yanında:** `OpenH264 Video Codec provided by Cisco Systems, Inc.` (çevrilmez).
- **İndirme onayı:** İndirmenin doğrudan Cisco'nun resmi sunucusundan yapılacağı, dosyaların hiçbir yere gönderilmediği ve Cisco'nun bağlantı sırasında IP adresini göreceği belirtilir. Kurulumdan sonra internet gerekmez. İndirme boyutu doğrulanmış değerdir: 628 667 bayt (yaklaşık 0,6 MB).
- **Lisans penceresi:** BINARY_LICENSE.txt tam metni (koşullar ve AVC bildirimi dahil).
- **Gizlilik ifadesi (README/SECURITY):** "Dosyalarınız bilgisayarınızda kalır. Dönüşümler yerel olarak yapılır. İsteğe bağlı video bileşenleri yalnızca sizin isteğiniz üzerine resmi sağlayıcıdan indirilir."

## 6. Açık hukuki sorular (avukat ya da patent lisanslama uzmanı)

1. SSS "kurulum anında indirme"den söz ediyor. Kurulumdan sonra, uygulama içinden ve kullanıcı isteğiyle indirme bu koşulu karşılıyor mu? Firefox da OpenH264'ü sonradan, ayrı bir eklenti olarak indiriyor.
2. İkili indirildikten sonra pf-ffmpeg süreci içinde ara katmanla yükleniyor. Bu, koşul 1'deki "indirilmeden önce birleştirilmemiş olma" ile uyumlu mu? Teknik görüş: birleştirme yalnızca kullanıcının cihazında, indirmeden sonra oluyor.
3. "Kişisel ya da ücret alınmayan kullanım" sınırı: Pathfinder'ı ticari işte kullanan kullanıcı için durum.
4. MPEG LA havuzunun Via LA'ya geçişinden sonra Cisco lisansının sürekliliği.
5. Türkiye ve AB'de yazılım patentlerinin uygulanabilirliği.
6. §4'teki FFmpeg yerleşik çözücüleri, donanım kodlayıcıları, HEVC ve AAC.
7. Linux ikilisi imzasız. Hash sabitleme teknik riski azaltır; Cisco sunucusu ele geçirilirse oluşacak sorumluluk sorusu hukuki bir sorudur.

## 7. Yayın açısından özet

- **Paketlerde OpenH264 yok, Cisco koşulları teknik olarak uygulandı:** [TAMAM].
- **§6'daki sorular:** [DEĞERLENDİRME]. Sahibi §4'teki kararla riski kabul etti (ticari olmayan açık kaynak; itiraz gelirse kaldırma). Yayını engellemiyor.
- **[ENGEL]:** Yok.
