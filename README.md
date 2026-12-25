# Pathfinder File Converter

**Türkçe** · [English](README.en.md)

**Dosyalarınızı internete yüklemeden dönüştürün.** Word, Excel, PowerPoint, PDF, fotoğraf, video ve ses dosyalarını pencereye bırakın, istediğiniz biçime tıklayın. Sonuç, orijinal dosyanın yanına kaydedilir. Bütün iş kendi bilgisayarınızda yapılır: hesap açılmaz, reklam gösterilmez, kullanım bilgisi hiçbir yere gönderilmez.

[**Pathfinder 0.2.0'ı indir**](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.0) · [Resimli tur](docs/tour.tr.md) · [Teknik rehber](docs/guide.tr.md) · [Sürüm geçmişi](CHANGELOG.md)

![Pathfinder'ın ana penceresi: resimler, video, ses, PDF ve belgeler kendi renklerindeki klasörlerde](docs/screenshots/window-tr.png)

Linux ve Windows 11 (önizleme) için hazır paketler var. Arayüz Türkçe ve İngilizcedir.

## 0.2.0 ile gelenler

- **Office belgeleri PDF'e dönüşüyor.** Word, Excel ve PowerPoint dosyalarının yanında OpenDocument dosyaları (ODT, ODS) da açılıyor. Bilgisayarınızda bir ofis programı olması gerekmiyor.
- **Word ve ODT dosyalarından e-kitap yapılıyor.** Kitabın adını, yazarını, dilini, kapağını ve bölümlerini siz seçiyorsunuz.
- **PDF sayfaları düzenleniyor.** PDF'leri birleştirebilir, sayfaları sıralayabilir, döndürebilir, silebilir ve ayırabilirsiniz.
- **Hareketli GIF'ler hareketli kalıyor.** Küçültürken de WebP'ye çevirirken de. (Çok uzun ya da büyük olanların WebP'si tek kare olur; program bunu söyler.)
- **Videodaki yazı biçimli altyazılar korunuyor.** MP4, MOV, MKV ve WebM çıktılarında.
- **Arayüz renklendi.** Her dosya türünün kendi rengi var ve üç görünüşten birini seçebiliyorsunuz.

Bütün değişiklikler [sürüm geçmişinde](CHANGELOG.md).

## Neyi neye çevirir?

| Elinizdeki dosya | Çevirebileceğiniz biçimler |
|---|---|
| **Word**<br>`.docx` `.docm` `.dotx` `.dotm` | PDF, EPUB (e-kitap) |
| **Excel**<br>`.xlsx` `.xlsm` `.xltx` `.xltm` | PDF |
| **PowerPoint**<br>`.pptx` `.pptm` `.ppsx` `.ppsm` `.potx` `.potm` | PDF |
| **OpenDocument metin**<br>`.odt` `.ott` `.fodt` | PDF, EPUB (e-kitap) |
| **OpenDocument tablo**<br>`.ods` `.ots` `.fods` | PDF |
| **PDF**<br>`.pdf` | JPG, PNG, WebP (her sayfa ayrı bir resim)<br>Birleştirilmiş, sıralanmış, ayrılmış ya da küçültülmüş PDF |
| **Fotoğraf ve resim**<br>`.jpg` `.png` `.webp` `.heic` `.heif` `.avif` `.jxl` `.gif` `.tiff` `.bmp` | JPG, PNG, WebP, AVIF, GIF, TIFF, BMP, ICO, PDF |
| **Simge**<br>`.ico` | PNG, JPG, WebP, BMP, GIF |
| **Çizim**<br>`.svg` | PNG, JPG, WebP, ICO, PDF |
| **Video**<br>`.mp4` `.m4v` `.mov` `.mkv` `.webm` `.avi` | MP4, MOV, MKV, WebM, AVI, GIF<br>Yalnız sesi: MP3, M4A, WAV, FLAC, OGG |
| **Ses**<br>`.mp3` `.m4a` `.aac` `.wav` `.flac` `.ogg` `.opus` | MP3, M4A, WAV, FLAC, OGG |

Pathfinder her satırda o dosya türünün çevrilebildiği biçimleri gösterir. HEIC, JPEG XL ve SVG açılır ama bu biçimlerde kayıt yapılmaz. Küçük istisnalar: HEIC'ten ICO yapılmaz; `.aac` M4A, `.opus` OGG, `.m4v` MP4 sayılır, aralarında dönüşüm yoktur.

Bilmeniz gerekenler:

- Eski Office dosyaları (`.doc`, `.xls`, `.ppt`) ve parolalı belgeler açılmaz.
- Office belgelerindeki makrolar hiçbir zaman çalıştırılmaz.
- Birden çok sayfası olan TIFF taramaları tek bir PDF'e ya da resim klasörüne dönüşür, sayfa kaybolmaz.
- Videodan yapılan GIF en çok ilk 30 saniyeyi alır; uzun kenarı en çok 640 pikseldir.
- MP4, MOV ve MKV arasında, içerik uygunsa görüntü yeniden sıkıştırılmadan taşınır ve kalitesi değişmez. Ses yeni dosyaya uymuyorsa AAC'ye (en çok stereo) çevrilir.
- HDR fotoğrafların renkleri normal ekranlara uyarlanır. HDR videolarda bu, video yeniden sıkıştırılırken yapılır; olduğu gibi taşınan video HDR kalır.
- Şarkı adı, sanatçı ve albüm kapağı gibi etiketler, siz açmadıkça çıktıya geçmez. Kalmalarını istiyorsanız **Ayarlar → Gelişmiş mod** altındaki **Konum ve cihaz bilgilerini çıktıya aktar** seçeneğini açın. (M4A'ya kapak, WAV'a hiçbir etiket yazılmaz.)
- Excel'de, biçimi bilgisayara bırakılmış tarih ve sayılar, bilgisayarınızın bölge ayarı Türkiye ise Türkçe, değilse ABD düzeninde yazılır (o zaman 3 Nisan 2026, 4/3/2026 olur). Kâğıt boyunu yazmayan Excel ve ODS dosyaları da Türkiye ayarında A4, başka ayarlarda ABD'nin Letter boyuyla çıkar.

## Office belgelerinden PDF

![Örnek Word, Excel ve PowerPoint dosyalarından Pathfinder'ın ürettiği PDF'ler](docs/screenshots/output-tr.png)

Yukarıdaki sayfalar, örnek dosyalardan Pathfinder ile üretilmiş PDF'lerdir. Tablolar, grafikler, resimler, üst ve alt bilgiler, dipnotlar, yazı kutuları ve denklemler PDF'e geçer. Dönüştürücü Pathfinder'ın kendi parçasıdır; arkada başka bir program çalışmaz.

**Bir şey eksik kalırsa söyler.** Aktarılamayan ya da değiştirilen şeyler dosyanın yanında yazar (satır ve sayfa kaymaları bu listeye girmez):

![Belgeler listesi: bir belgenin yanında, yorumların PDF'te olmadığını söyleyen not açık](docs/screenshots/documents-tr.png)

**Sonuç Word'dekine ne kadar benziyor?** Word'ün sayfa sayısını içine yazdığı, herkese açık, 2 ile 44 sayfa arasındaki 637 belgeyle denedik (bir bölümünü geliştirirken de kullandık):

| Sayfa sayısı | Belge |
|---|---|
| Word'dekiyle aynı | 586 (yüzde 92) |
| Bir sayfa farklı | 40 |
| Daha çok farklı | 11 |

Calibri, Cambria, Arial, Times New Roman ve Courier New yerine, harfleri aynı genişlikte olan açık lisanslı yazı tipleri kullanılır. Öteki yazı tipleri benzeriyle yazılır ve bu, sonucun yanında belirtilir. Önemli bir belgeyi göndermeden önce PDF'e bir kez göz atın.

## Word dosyasından e-kitap

![E-kitap ayarları: ad, yazar, dil, kapak ve bulunan bölümler](docs/screenshots/ebook-tr.png)

**EPUB** düğmesi, Word ya da ODT dosyasını telefon, tablet ve e-kitap okuyucular için kitaba çevirir. Yanındaki çark simgesi ayarları açar: başlıklardan ya da "Bölüm 1" gibi satırlardan bulunan bölümleri, kitabı oluşturmadan önce orada görürsünüz.

## PDF sayfaları

![PDF sayfaları penceresi: on dört sayfalık bir belge, iki sayfa seçili](docs/screenshots/pages-tr.png)

PDF satırındaki **Sayfalar** düğmesi belgeyi sayfa sayfa açar. Sayfaları sürükleyerek sıralayın, seçtiklerinizi döndürün ya da silin. Başka PDF'ler ekleyip hepsini tek dosyada birleştirin, seçtiğiniz sayfaları ayırın ya da her sayfayı ayrı kaydedin. Yer imleri, bağlantılar ve form alanlarındaki değerler korunur. Orijinal PDF değişmez.

## Dosya küçültme

![Küçült menüsü: hazır boyut sınırları ve MB cinsinden özel sınır](docs/screenshots/size-tr.png)

E-posta ya da form bir boyut sınırı koyuyorsa **Küçült** menüsünden sınırı seçin veya kendiniz yazın. Pathfinder o sınıra sığan en iyi kaliteyi arar. Resimlerde, hareketli GIF'lerde ve taranmış PDF'lerde çalışır. Taranmış PDF'te yalnız sayfa resimleri küçülür, yazılar seçilebilir kalır. Sınıra sığmıyorsa bunu söyler ve yeni dosya bırakmaz. Video küçültme henüz yok.

## Üç görünüş

![Aynı pencere üç görünüşte: Klasör, Kadran ve Sade](docs/screenshots/looks-tr.png)

**Ayarlar → Arayüz** bölümünden seçin: **Klasör** her türü kendi renginde bir klasöre koyar, **Kadran** renkli cam kartlar kullanır, **Sade** ise gri tonlardadır, çok az renk kullanır.

Hepsini adım adım görmek için [resimli tura](docs/tour.tr.md) bakın.

## Gizlilik ve güvenlik

Çevrimiçi dönüştürücüler önce dosyayı yüklemenizi ister. Sözleşmeler, tahlil sonuçları, aile fotoğrafları ya da henüz yayımlanmamış işler için bu iyi bir yol değil. Pathfinder aynı işi dosyanızı hiçbir yere göndermeden yapar.

| Pathfinder ne yapar? | Nasıl kontrol edersiniz? |
|---|---|
| **Dönüşümü bilgisayarınızda yapar.** Yükleme, hesap, telemetri, çökme raporu ve güncelleme denetimi yoktur. | Tek ağ kodu, aşağıda anlatılan [`net.rs`](src-tauri/src/components/net.rs) dosyasındadır. |
| **Video motorunu çevrimdışı tutar.** Paketteki FFmpeg ağ desteği olmadan derlenir. | Pathfinder'ın klasöründe (`.deb` için `/usr/lib/pathfinder`) `./pf-ffmpeg -protocols` komutu yalnızca `file` ve `pipe` gösterir. |
| **Konum ve cihaz bilgilerini aktarmaz.** Siz ayarlardan açmadıkça fotoğraf, video ve sesteki konum, cihaz, tarih, yazar gibi etiketler çıktıya geçmez. Ses ve altyazı dili ile bölüm başlıkları kalır. | Bir fotoğrafı dönüştürüp sonucu ExifTool gibi bir araçla inceleyin. |
| **Her dosyayı ayrı bir süreçte işler.** Bozuk bir dosya uygulamayı kapatmaz. Dönüştürücü süreç, bilgisayarın belleğinin en çok dörtte üçünü kullanabilir; Linux'ta bu sınır video motorunu kapsamaz. | [`worker.rs`](src-tauri/src/worker.rs) dosyasına bakın. |
| **Orijinallerinizi korur.** Var olan dosyaların üzerine yazmaz, yarım kalan çıktıyı temizler. | [`write.rs`](crates/pf-convert/src/write.rs) dosyasına bakın. |

**Tek indirme.** Linux'ta bazı MP4, MOV ve MKV dönüşümleri Cisco'nun ücretsiz OpenH264 bileşenini ister. Pathfinder önce size sorar, bileşeni Cisco'dan bir kez indirir (yaklaşık 0,6 MB) ve uygulamaya gömülü SHA-256 değeriyle doğrular. Dosyalarınız bu isteğe hiçbir şekilde girmez. Windows'ta bunun yerine sistemle gelen video kodlayıcısı kullanılır.

**İddia etmediklerimiz:**

- Pathfinder bağımsız bir güvenlik denetiminden geçmedi.
- Ayrı süreçler çökmeleri sınırlar ama tam bir kum havuzu değildir; sizin kullanıcı izinlerinizle çalışır.
- Etiketleri çıkarmak anonimleştirmek değildir. İçerikteki yüzler, sesler ve yazılar olduğu gibi kalır.
- Paketler imzasızdır. `SHA256SUMS.txt` bozuk indirmeyi yakalar, yayıncının kim olduğunu kanıtlamaz.
- Windows'ta arayüz Microsoft'un WebView2 bileşenini kullanır. Bileşeni Microsoft kendi gizlilik koşullarıyla ayrıca günceller; bilgisayarda yoksa kurulum programı indirir.

Bir güvenlik sorunu mu buldunuz? Lütfen [gizli olarak bildirin](SECURITY.md).

## Kurulum

Dosyaları [0.2.0 sürümünden](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.0) indirin.

| Sistem | Dosya | Nasıl? |
|---|---|---|
| Windows 11 (önizleme) | `Pathfinder-0.2.0-windows-x64-setup.exe` | Çalıştırın; yönetici izni gerekmez |
| Windows 11, kurulumsuz (önizleme) | `Pathfinder-0.2.0-windows-x64-portable.zip` | Açıp `Pathfinder.exe` dosyasını çalıştırın |
| Çoğu Linux masaüstü | `pathfinder-0.2.0-linux-x86_64.AppImage` | Çalıştırma izni verip açın |
| Ubuntu 22.04+, Debian 12+ | `pathfinder_0.2.0_amd64.deb` | `sudo apt install ./pathfinder_0.2.0_amd64.deb` |
| Linux, kurulumsuz | `pathfinder-0.2.0-linux-x86_64.tar.gz` | Açıp `pathfinder` dosyasını çalıştırın |

0.1.0 kuruluysa yeni sürümü üstüne kurun; ayarlarınız kalır. Windows'ta kurulum programı önce eski sürümün kaldırıcısını açar: **Kaldır**'a, bitince **Kapat**'a basın. Pathfinder güncellemeleri kendiliğinden denetlemez; yeni sürümler [sürümler sayfasında](https://github.com/Helyosfer/pathfinder-file-converter/releases) çıkar.

**Windows önizlemesi.** Paketler imzasız olduğu için Windows, bilgisayarınızı koruduğunu ya da yayıncının bilinmediğini söyleyebilir. Yalnızca dosyayı bu depodan indirdiyseniz ve sağlama değeri tutuyorsa devam edin. Windows 11'de Akıllı Uygulama Denetimi (Smart App Control) açıksa Pathfinder hiç çalışmayabilir. Bu korumayı kapatmanızı önermiyoruz; imzalı bir sürümü bekleyin.

**Linux.** Paketler sisteminizdeki WebKitGTK 4.1 ve GTK 3'ü kullanır, glibc 2.35 ya da daha yenisini ister. `.deb` eksikleri kendisi kurar; AppImage ve arşiv için [rehbere bakın](docs/guide.tr.md#requirements).

İndirdiğiniz dosyayı doğrulamak için, `SHA256SUMS.txt` ile aynı klasörde:

```sh
# Linux
sha256sum -c --ignore-missing SHA256SUMS.txt
```

```powershell
# Windows PowerShell: çıkan değeri SHA256SUMS.txt içindekiyle karşılaştırın
Get-FileHash .\Pathfinder-0.2.0-windows-x64-setup.exe
```

### Denenen ve denenmeyen sistemler

- **Windows 11, NVIDIA RTX 4070 SUPER:** Kurulumsuz ZIP denendi. Kurulum programının son hâli çalıştırılmadı; 0.1.0'ın üstüne kurma ve kaldırma bir gün önceki derlemeyle denendi.
- **Linux:** Arşiv ve AppImage Ubuntu 26.04'te, sanal bir ekranda denendi. `.deb` temiz bir Ubuntu 22.04 kapsayıcısında 0.1.0'ın üstüne kuruldu, penceresi açılmadan kullanıldı ve kaldırıldı.
- **Arch Linux, NVIDIA RTX 5060 Laptop:** Video ve belge dönüşümleri bu sürümün erken bir derlemesiyle denendi; son paketler orada yeniden denenmedi.
- **Denenmedi:** Pathfinder'ın hiç kurulmadığı bir Windows bilgisayarına ilk kurulum, Windows 10, Windows "N" sürümleri, WebView2'si olmayan bilgisayarlar, Windows'ta AMD ve Intel ekran kartları. Linux'ta Cisco bileşeni bu sürümle yeniden denenmedi. Word'den yapılan e-kitaplar EPUBCheck ile denetlendi ama gerçek bir telefonda ya da okuyucuda açılmadı.

Başka sistemlerde de çalışabilir. Bir sorunla karşılaşırsanız [bildirin](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose).

## Açık kaynak

Pathfinder, Tauri ile Rust ve TypeScript kullanılarak yazıldı. [MIT](LICENSE-MIT) veya [Apache 2.0](LICENSE-APACHE) lisanslarından dilediğinizle kullanabilirsiniz. Belge sayfalarını dizerken açık kaynaklı [Typst](https://github.com/typst/typst) motorundan yararlanır. Paketlerde ayrıca LGPL lisanslı FFmpeg 9.1 (FFmpeg projesinin henüz bir sürüme girmemiş 29 düzeltmesiyle) ve LAME 4.1 bulunur. Kaynakları ve derleme betikleri sürümle birlikte yayımlanır. [Üçüncü taraf lisansları](THIRD_PARTY_LICENSES.md)

[Kaynaktan derleme](docs/guide.tr.md#build) · [Katkıda bulunma](CONTRIBUTING.md) · [Yol haritası](ROADMAP.md) · [Hata bildirme](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose)

<sub>Ekran görüntüleri uygulamanın kendi arayüzünden, koyu temada ve uydurma örnek dosyalarla alınmıştır. Pathfinder bilgisayarınızın açık ya da koyu temasına uyar.</sub>
