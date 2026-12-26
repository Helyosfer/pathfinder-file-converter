# Pathfinder File Converter

**Türkçe** · [English](README.en.md)

**Dosyalarınızı internete yüklemeden dönüştürün.** Word, Excel, PowerPoint, PDF, fotoğraf, video, ses ve altyazı dosyalarını pencereye bırakın, istediğiniz biçime tıklayın. Sonuç, orijinal dosyanın yanına kaydedilir. Bütün iş kendi bilgisayarınızda yapılır: hesap açılmaz, reklam gösterilmez, kullanım bilgisi hiçbir yere gönderilmez.

[**Pathfinder 0.2.1'i indir**](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.1) · [Resimli tur](docs/tour.tr.md) · [Teknik rehber](docs/guide.tr.md) · [Sürüm geçmişi](CHANGELOG.md)

![Pathfinder'ın ana penceresi: resimler, video, ses, PDF ve belgeler kendi renklerindeki klasörlerde](docs/screenshots/window-tr.png)

Linux ve Windows 11 (önizleme) için hazır paketler var. Arayüz Türkçe ve İngilizcedir.

## 0.2.1 ile gelenler

- **Altyazılar dönüşüyor.** SRT, WebVTT ve ASS dosyaları birbirine ve düz metne çevriliyor. Süreleri yazılı bir metinden de altyazı yapılıyor; örneğin bir YouTube dökümünden ya da şarkı sözünden.
- **Eski altyazılardaki bozuk Türkçe harfler düzeliyor.** `þarký` ya da `ÅŸarkÄ±` diye görünen yazı yeniden `şarkı` oluyor.
- **TS videolar açılıyor.** İndirilmiş filmler, TV kayıtları ve eski kameraların videoları (`.ts`, `.mts`, `.m2ts`) MP4'e çevriliyor. Çoğunda görüntü yeniden sıkıştırılmadan taşınıyor: iş kısa sürüyor ve görüntünün kalitesi değişmiyor.
- **Excel dosyaları bilgisayarınızın bölgesine uyuyor.** Biçimi bilgisayara bırakılmış tarihler, sayılar ve para birimleri yalnız Türkiye ve ABD'de değil, 362 bölge ayarında daha Windows'taki gibi yazılıyor.
- **Kameranın görüntünün içine yazdığı bilgiler de siliniyor.** Eski kameralar çekim tarihini, konumu ve modeli görüntünün içine de yazar; siz açmadıkça bunlar da çıktıya geçmiyor.

0.2.0 ile Office belgelerinden PDF, e-kitap ve PDF sayfalarını düzenleme gelmişti. Bütün değişiklikler [sürüm geçmişinde](CHANGELOG.md).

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
| **Video**<br>`.mp4` `.m4v` `.mov` `.mkv` `.webm` `.avi` `.ts` `.mts` `.m2ts` | MP4, MOV, MKV, WebM, AVI, GIF<br>Yalnız sesi: MP3, M4A, WAV, FLAC, OGG |
| **Ses**<br>`.mp3` `.m4a` `.aac` `.wav` `.flac` `.ogg` `.opus` | MP3, M4A, WAV, FLAC, OGG |
| **Altyazı**<br>`.srt` `.vtt` `.ass` `.ssa` | SRT, VTT (WebVTT), ASS, TXT (düz metin) |
| **Süreleri yazılı metin**<br>`.txt` | SRT, VTT (WebVTT), ASS |

Pathfinder her satırda o dosya türünün çevrilebildiği biçimleri gösterir. HEIC, JPEG XL, SVG ve TS açılır ama bu biçimlerde kayıt yapılmaz. Küçük istisnalar: HEIC'ten ICO yapılmaz; `.aac` M4A, `.opus` OGG, `.m4v` MP4, `.ssa` ASS sayılır, aralarında dönüşüm yoktur.

Bilmeniz gerekenler:

- Eski Office dosyaları (`.doc`, `.xls`, `.ppt`) ve parolalı belgeler açılmaz.
- Office belgelerindeki makrolar hiçbir zaman çalıştırılmaz.
- Birden çok sayfası olan TIFF taramaları tek bir PDF'e ya da resim klasörüne dönüşür, sayfa kaybolmaz.
- Videodan yapılan GIF en çok ilk 30 saniyeyi alır; uzun kenarı en çok 640 pikseldir.
- MP4, MOV, MKV ve TS dosyaları MP4, MOV ya da MKV'ye çevrilirken, içerik uygunsa görüntü yeniden sıkıştırılmadan taşınır ve kalitesi değişmez. Ses yeni dosyaya uymuyorsa AAC'ye (en çok stereo) çevrilir.
- Birden çok kanal içeren TV kaydından görüntüsü en büyük olan alınır. Teletekst ve resim olarak saklanan altyazılar MP4'e geçmez. Program ikisini de sonucun yanında belirtir.
- HDR fotoğrafların renkleri normal ekranlara uyarlanır. HDR videolarda bu, video yeniden sıkıştırılırken yapılır; olduğu gibi taşınan video HDR kalır.
- Şarkı adı, sanatçı ve albüm kapağı gibi etiketler, siz açmadıkça çıktıya geçmez. Kalmalarını istiyorsanız **Ayarlar → Gelişmiş mod** altındaki **Konum ve cihaz bilgilerini çıktıya aktar** seçeneğini açın. (M4A'ya kapak, WAV'a hiçbir etiket yazılmaz.)
- Excel'de, biçimi bilgisayara bırakılmış tarih, sayı ve para birimleri bilgisayarınızın bölge ayarına göre yazılır: 3 Nisan 2026, Türkiye'de 3.04.2026, ABD'de 4/3/2026 olur. Kâğıt boyunu yazmayan Excel ve ODS dosyaları da bölgeye göre A4 ya da Letter çıkar.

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

## Altyazılar

![Altyazı listesi: eski bir film altyazısının yanında SRT (UTF-8) düğmesi var; video dökümü ve ASS dosyası SRT olmuş](docs/screenshots/subtitles-tr.png)

SRT, WebVTT ve ASS dosyalarını birbirine ya da düz metne çevirin. Süreleri yazılı bir `.txt` dosyası da (YouTube dökümü, `[01:15]` gibi süreleri olan şarkı sözü) altyazı olur. Eski kodlamayla kaydedilmiş dosyalarda fazladan bir düğme çıkar, örneğin **SRT (UTF-8)**: aynı altyazıyı bugünkü oynatıcıların tanıdığı UTF-8 ile yeniden yazar. ASS dosyasındaki birden çok yazı biçimi ya da elle verilmiş yerler yeni biçime sığmıyorsa program bunu sonucun yanında belirtir.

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
| **Konum ve cihaz bilgilerini aktarmaz.** Siz ayarlardan açmadıkça fotoğraf, video ve sesteki konum, cihaz, tarih, yazar gibi etiketler çıktıya geçmez. Eski kameraların görüntünün içine yazdığı tarih ve konum da silinir. Ses ve altyazı dili ile bölüm başlıkları kalır. | Bir fotoğrafı dönüştürüp sonucu ExifTool gibi bir araçla inceleyin. |
| **Her dosyayı ayrı bir süreçte işler.** Bozuk bir dosya uygulamayı kapatmaz. Dönüştürücü süreç, bilgisayarın belleğinin en çok dörtte üçünü (bu 3 GB'tan azsa 3 GB) kullanabilir; Linux'ta ekran kartıyla kodlanan video bu sınırın dışındadır. | [`worker.rs`](src-tauri/src/worker.rs) dosyasına bakın. |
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

Dosyaları [0.2.1 sürümünden](https://github.com/Helyosfer/pathfinder-file-converter/releases/tag/v0.2.1) indirin.

| Sistem | Dosya | Nasıl? |
|---|---|---|
| Windows 11 (önizleme) | `Pathfinder-0.2.1-windows-x64-setup.exe` | Çalıştırın; yönetici izni gerekmez |
| Windows 11, kurulumsuz (önizleme) | `Pathfinder-0.2.1-windows-x64-portable.zip` | Açıp `Pathfinder.exe` dosyasını çalıştırın |
| Çoğu Linux masaüstü | `pathfinder-0.2.1-linux-x86_64.AppImage` | Çalıştırma izni verip açın |
| Ubuntu 22.04+, Debian 12+ | `pathfinder_0.2.1_amd64.deb` | `sudo apt install ./pathfinder_0.2.1_amd64.deb` |
| Linux, kurulumsuz | `pathfinder-0.2.1-linux-x86_64.tar.gz` | Açıp `pathfinder` dosyasını çalıştırın |

Eski bir sürüm kuruluysa yenisini üstüne kurun; ayarlarınız kalır. Windows'ta kurulum programı önce eski sürümün kaldırıcısını açar: **Kaldır**'a, bitince **Kapat**'a basın. Pathfinder güncellemeleri kendiliğinden denetlemez; yeni sürümler [sürümler sayfasında](https://github.com/Helyosfer/pathfinder-file-converter/releases) çıkar.

**Windows önizlemesi.** Paketler imzasız olduğu için Windows, bilgisayarınızı koruduğunu ya da yayıncının bilinmediğini söyleyebilir. Yalnızca dosyayı bu depodan indirdiyseniz ve sağlama değeri tutuyorsa devam edin. Windows 11'de Akıllı Uygulama Denetimi (Smart App Control) açıksa Pathfinder hiç çalışmayabilir. Bu korumayı kapatmanızı önermiyoruz; imzalı bir sürümü bekleyin.

**Linux.** Paketler sisteminizdeki WebKitGTK 4.1 ve GTK 3'ü kullanır, glibc 2.35 ya da daha yenisini ister. `.deb` eksikleri kendisi kurar; AppImage ve arşiv için [rehbere bakın](docs/guide.tr.md#requirements).

İndirdiğiniz dosyayı doğrulamak için, `SHA256SUMS.txt` ile aynı klasörde:

```sh
# Linux
sha256sum -c --ignore-missing SHA256SUMS.txt
```

```powershell
# Windows PowerShell: çıkan değeri SHA256SUMS.txt içindekiyle karşılaştırın
Get-FileHash .\Pathfinder-0.2.1-windows-x64-setup.exe
```

### Denenen ve denenmeyen sistemler

- **Windows 11, NVIDIA RTX 4070 SUPER:** Kurulumsuz ZIP denendi ve programın bütün testleri orada da geçti. Son derlemelerden biriyle 2 GB'lık iki film baştan sona MP4'e çevrildi; görüntü ve ses kaynakla birebir aynı çıktı. Kurulum programı 0.2.0'ın üstüne kuruldu; ayarlar yerinde kaldı.
- **Linux:** Arşiv ve AppImage Ubuntu 26.04'te, sanal bir ekranda denendi. `.deb` temiz bir Ubuntu 22.04 kapsayıcısında 0.2.0'ın üstüne kuruldu, penceresi açılmadan kullanıldı ve kaldırıldı. Ekran kartıyla kodlama bir AMD kartla denendi.
- **TS kayıtları:** Herkese açık 266 gerçek kayıttan (TV yayınları, kameralar, bilerek bozulmuş örnekler) 234'ü MP4'e çevrildi. Kalanların görüntüsü eksikti ya da çözülemeyen bir türdeydi.
- **Arch Linux, NVIDIA RTX 5060 Laptop:** Yalnız 0.2.0'ın erken bir derlemesi denenmişti.
- **Denenmedi:** Pathfinder'ın hiç kurulmadığı bir Windows bilgisayarına ilk kurulum, Windows 10, Windows "N" sürümleri, WebView2'si olmayan bilgisayarlar, Windows'ta AMD ve Intel ekran kartları. Linux'ta Cisco bileşeni bu sürümle yeniden denenmedi. Word'den yapılan e-kitaplar EPUBCheck ile denetlendi ama gerçek bir telefonda ya da okuyucuda açılmadı.

Başka sistemlerde de çalışabilir. Bir sorunla karşılaşırsanız [bildirin](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose).

## Açık kaynak

Pathfinder, Tauri ile Rust ve TypeScript kullanılarak yazıldı. [MIT](LICENSE-MIT) veya [Apache 2.0](LICENSE-APACHE) lisanslarından dilediğinizle kullanabilirsiniz. Belge sayfalarını dizerken açık kaynaklı [Typst](https://github.com/typst/typst) motorundan yararlanır. Paketlerde ayrıca LGPL lisanslı FFmpeg 9.1 (FFmpeg projesinin henüz bir sürüme girmemiş 29 düzeltmesi ve kamera kayıtlarını silen kendi küçük süzgecimizle) ve LAME 4.1 bulunur. Kaynakları ve derleme betikleri sürümle birlikte yayımlanır. [Üçüncü taraf lisansları](THIRD_PARTY_LICENSES.md)

[Kaynaktan derleme](docs/guide.tr.md#build) · [Katkıda bulunma](CONTRIBUTING.md) · [Yol haritası](ROADMAP.md) · [Hata bildirme](https://github.com/Helyosfer/pathfinder-file-converter/issues/new/choose)

<sub>Ekran görüntüleri uygulamanın kendi arayüzünden, koyu temada ve uydurma örnek dosyalarla alınmıştır. Pathfinder bilgisayarınızın açık ya da koyu temasına uyar.</sub>
