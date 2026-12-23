# Pathfinder File Converter

[English](README.md) · **Türkçe**

**Masaüstünüz için gizliliğe önem veren bir dosya dönüştürücü.** Fotoğraf, video, ses ve PDF dosyalarınızı hiçbir yere yüklemeden dönüştürün. Hesap ve telemetri yok. Konum ve cihaz bilgileri varsayılan olarak dönüştürülen dosyalara aktarılmaz.

[**v0.1.0'ı indir**](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.1.0) · [Resimli rehber](docs/tour.tr.md) · [Teknik rehber](docs/guide.tr.md) · [Güvenlik](SECURITY.md)

| Linux | Windows (önizleme) |
|---|---|
| ![Linux'ta Pathfinder ve dönüştürülmüş dosyalar](docs/screenshots/linux-main-tr.png) | ![Windows'ta Pathfinder ve dönüştürülmüş dosyalar](docs/screenshots/windows-main-tr.png) |

## Neden var?

Çevrimiçi dönüştürücüler önce dosyayı yüklemenizi ister. Sözleşmeler, tahlil sonuçları, aile fotoğrafları ya da henüz yayımlanmamış işler için bu iyi bir yol değil. Pathfinder aynı işi kendi bilgisayarınızda yapar.

## Neler yapabilirsiniz?

- HEIC fotoğraflarını JPG'ye dönüştürebilir veya bir fotoğrafı PDF olarak kaydedebilirsiniz.
- Bir videonun sesini MP3 olarak kaydedebilir veya kısa bir klibi GIF'e çevirebilirsiniz.
- PDF sayfalarını resim olarak dışa aktarabilir veya taranmış bir PDF'yi e-postaya sığacak kadar küçültebilirsiniz.
- Resim ya da taranmış PDF için bir boyut sınırı seçebilirsiniz; Pathfinder o sınıra sığan en iyi kaliteyi arar.

Dosyaları pencereye bırakın, biçime tıklayın, sonucu orijinalin yanında bulun. Orijinal dosya hiçbir zaman değiştirilmez, üzerine yazılmaz.

| Tür | Okur | Yazar |
|---|---|---|
| Resim | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, HEIC, JPEG XL, SVG | PNG, JPEG, WebP, GIF, BMP, TIFF, ICO, AVIF, PDF |
| Video | MP4, MOV, MKV, WebM, AVI | MP4, MOV, MKV, WebM, AVI, GIF veya yalnızca ses |
| Ses | MP3, WAV, FLAC, OGG, M4A, sesli mesajlar | MP3, WAV, FLAC, OGG, M4A |
| PDF | PDF | PNG, JPEG, WebP veya daha küçük bir PDF |

Her dosya her biçime dönüşmez; uygulama her dosya için uygun seçenekleri gösterir. Ofis belgeleri henüz desteklenmiyor.

## Gizlilik ve güvenlik

![Konum ve cihaz bilgisi ayarı varsayılan olarak kapalı](docs/screenshots/linux-privacy-en.png)

| Pathfinder ne yapar? | Nasıl kontrol edersiniz? |
|---|---|
| **Dönüşümü bilgisayarınızda yapar.** Yükleme, hesap, telemetri, çökme raporu ve güncelleme denetimi yoktur. | Tek ağ kodu, aşağıda anlatılan [`net.rs`](src-tauri/src/components/net.rs) dosyasındadır. |
| **Video motorunu çevrimdışı tutar.** Paketteki FFmpeg ağ desteği olmadan derlenir. | `pf-ffmpeg -protocols` komutu yalnızca `file` ve `pipe` gösterir. |
| **Meta veriyi varsayılan olarak aktarmaz.** Konum, cihaz, tarih ve diğer etiketler çıktıya geçmez. Ses ve altyazı dili ile bölüm başlıkları kalır. | Bir fotoğrafı dönüştürüp sonucu ExifTool gibi bir araçla inceleyin. |
| **Her dosyayı ayrı bir süreçte işler.** Dönüştürücüyü çökerten ya da donduran bozuk bir dosya uygulamayı kapatmaz. | [`worker.rs`](src-tauri/src/worker.rs) dosyasına bakın. |
| **Orijinallerinizi korur.** Var olan dosyaların üzerine yazmaz, yarım kalan çıktıyı temizler. | [`write.rs`](crates/pf-convert/src/write.rs) dosyasına bakın. |

**Tek indirme.** Linux'ta bazı MP4, MOV ve MKV dönüşümleri Cisco'nun ücretsiz OpenH264 bileşenini ister. Pathfinder önce size sorar, bileşeni Cisco'dan bir kez indirir (yaklaşık 0,6 MB) ve uygulamaya gömülü SHA-256 değeriyle doğrular. Dosyalarınız bu isteğe hiçbir şekilde girmez. Windows'ta bunun yerine sistemle gelen video kodlayıcısı kullanılır.

**İddia etmediklerimiz:**

- Pathfinder bağımsız bir güvenlik denetiminden geçmedi.
- Ayrı süreçler çökmeleri sınırlar ama tam bir kum havuzu değildir; sizin kullanıcı izinlerinizle çalışır.
- Meta veriyi çıkarmak anonimleştirmek değildir. İçerikteki yüzler, sesler ve yazılar olduğu gibi kalır.
- v0.1.0 paketleri imzasızdır. `SHA256SUMS.txt` bozuk indirmeyi yakalar, yayıncının kim olduğunu kanıtlamaz.
- Windows'ta arayüz Microsoft'un WebView2 bileşenini kullanır. Bileşeni Microsoft kendi gizlilik koşullarıyla ayrıca günceller; bilgisayarda yoksa kurulum programı indirir.

Bir sorun mu buldunuz? Lütfen [gizli olarak bildirin](SECURITY.md).

## Kurulum

Dosyaları [v0.1.0 sürümünden](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.1.0) indirin.

| Sistem | Dosya | Nasıl? |
|---|---|---|
| Çoğu Linux masaüstü | `pathfinder-0.1.0-linux-x86_64.AppImage` | Çalıştırma izni verip açın |
| Ubuntu 22.04+, Debian 12+ | `pathfinder_0.1.0_amd64.deb` | `sudo apt install ./pathfinder_0.1.0_amd64.deb` |
| Linux, kurulumsuz | `pathfinder-0.1.0-linux-x86_64.tar.gz` | Açıp `pathfinder` dosyasını çalıştırın |
| Windows 11 (önizleme) | `Pathfinder-0.1.0-windows-x64-setup.exe` | Çalıştırın; yönetici izni gerekmez |
| Windows 11, kurulumsuz (önizleme) | `Pathfinder-0.1.0-windows-x64-portable.zip` | Açıp `Pathfinder.exe` dosyasını çalıştırın |

Linux paketleri sisteminizdeki WebKitGTK 4.1 ve GTK 3'ü kullanır, glibc 2.35 ya da daha yenisini ister. `.deb` eksikleri kendisi kurar; AppImage ve arşiv için [rehbere bakın](docs/guide.tr.md#requirements).

Linux'ta indirmeyi doğrulamak için aynı klasörde şunu çalıştırın:

```sh
sha256sum -c --ignore-missing SHA256SUMS.txt
```

**Windows önizlemesi.** Paketler imzasız olduğu için Windows, bilgisayarınızı koruduğunu ya da yayıncının bilinmediğini söyleyebilir. Yalnızca dosyayı bu depodan indirdiyseniz ve sağlama değeri tutuyorsa devam edin. Windows 11'de Akıllı Uygulama Denetimi (Smart App Control) açıksa Pathfinder hiç çalışmayabilir. Bu korumayı kapatmanızı önermiyoruz; Linux paketlerini kullanın ya da imzalı bir sürümü bekleyin. Önizleme Windows 11'de sınandı, Windows 10'da sınanmadı.

**Denenen sistemler:** NVIDIA RTX 5060 Laptop ekran kartlı Arch Linux ve NVIDIA RTX 4070 SUPER ekran kartlı Windows 11. `.deb` temiz bir Ubuntu 22.04 kapsayıcısına kuruldu ve dönüştürücüleri pencere açılmadan denendi. Denenmeyenler: Windows 10 ve Linux'ta RTX 4070 SUPER. Diğer ekran kartları çalışabilir ama daha az denendi. Ayrıntılar [teknik rehberde](docs/guide.tr.md).

## Açık kaynak

Pathfinder, Tauri ile Rust ve TypeScript kullanılarak yazıldı. [MIT](LICENSE-MIT) veya [Apache 2.0](LICENSE-APACHE) lisanslarından dilediğinizle kullanabilirsiniz. Paketlerde ayrıca LGPL lisanslı FFmpeg 9.1 (FFmpeg projesinin henüz bir sürüme girmemiş 29 düzeltmesiyle) ve LAME 4.1 bulunur. Kaynakları ve derleme betikleri sürümle birlikte yayımlanır. [Üçüncü taraf lisansları](THIRD_PARTY_LICENSES.md)

[Kaynaktan derleme](docs/guide.tr.md#build) · [Katkıda bulunma](CONTRIBUTING.md) · [Yol haritası](ROADMAP.md) · [Hata bildirme](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose)
