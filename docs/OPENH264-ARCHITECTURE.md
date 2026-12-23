# OpenH264: isteğe bağlı bileşen mimarisi

Durum: uygulanıyor (2026-12-21, dal `openh264`). Resmi kaynak araştırması: `docs/openh264/arastirma-2026-12-21.md`. Lisans değerlendirmesi: `docs/OPENH264-LICENSING.md`.

## 1. Sorun

Linux v0.1.0 RC paketlerinde `pf-ffmpeg`'e OpenH264 v2.7.0 kaynaktan derlenip statik bağlanıyordu.

- Cisco'nun MPEG LA AVC/H.264 patent lisansı yalnızca **Cisco'nun kendi dağıttığı ikili** için geçerli. Ayrıca o ikili son kullanıcının cihazına ayrıca indirilmiş olmalı ve indirilmeden önce üçüncü taraf yazılımla birleştirilmemiş olmalı (BINARY_LICENSE koşul 1).
- Kaynaktan derlenen kopya bu kapsamı devralmaz.

Sahibinin kararı:
- Standart paketlerde OpenH264 kodu bulunmaz.
- Cisco'nun resmi ikilisini kullanıcı isterse uygulama içinden, doğrudan Cisco'dan indirir.
- Bileşen varsayılanda indirilmemiş ve kapalıdır.

## 2. Değerlendirilen seçenekler

| Seçenek | Özet | Sonuç |
|---|---|---|
| FFmpeg'i `libopenh264.so.8`'e dinamik bağlamak | `DT_NEEDED` yüzünden bileşen yoksa **pf-ffmpeg hiç açılmaz**; bütün video ve ses işleri durur | Reddedildi |
| B: ikinci ffmpeg ikilisi (yalnızca H.264 için, dinamik bağlı) | Çalışır, ama paket +37 MB büyür, iki ikilinin bakımı ve lisans/kaynak eşleştirmesi gerekir. Kütüphaneyi bulmak için alt sürece `LD_LIBRARY_PATH` vermek gerekir | Reddedildi |
| C: çalışma anında yükleme, **ara katman** (seçildi) | FFmpeg'in libopenh264 kodlayıcısı derleme anında yalnızca `WelsCreateSVCEncoder`, `WelsDestroySVCEncoder` ve (configure için) `WelsGetCodecVersion` ister; geri kalan her şey bu işlevlerin döndürdüğü işlev tablosundan gider. Bu işlevleri sağlayan ~100 satırlık kendi C kodumuz statik bağlanır, gerçek kütüphaneyi çalışma anında yükler | **Seçildi** |

Seçimin nedenleri:
- OpenH264 için FFmpeg'de yama yok; mevcut `--enable-libopenh264` yolu aynen kullanılıyor.
- Tek ikili kalıyor.
- Bileşen yokken pf-ffmpeg'in diğer bütün işlevleri etkilenmiyor (ölçüldü).
- Yeni C bağımlılığı yok.
- Windows'ta aynı ara katman `LoadLibraryW` ile uyarlanabilir.

## 3. Bileşenler

### 3.1 Ara katman: `scripts/ffmpeg/openh264-shim/pf_openh264.c`

- **Lisans:** MIT OR Apache-2.0, bizim kodumuz.
- **Derleme:** `scripts/build-ffmpeg.sh`. OpenH264 v2.7.0 kaynak arşivinden **yalnızca** `codec/api/wels/*.h` başlıkları alınır (BSD-2-Clause). `libopenh264.a` adlı statik kütüphane yalnızca ara katmanı içerir. `openh264.pc`'yi betik yazar.
- **FFmpeg yapılandırması:** `--enable-libopenh264 --disable-decoder=libopenh264`. H.264 çözme FFmpeg'in kendi `h264` çözücüsüyle yapılır.
- **Yükleme:**
  - Ara katman yalnızca `PF_OPENH264_FD` ortam değişkenindeki dosya tanıtıcısından yükler (`dlopen("/proc/self/fd/N")`).
  - Yol, `PATH` ya da `LD_LIBRARY_PATH` araması yapılmaz.
  - `WelsGetCodecVersionEx` derlenen başlıkların major/minor sürümüyle (2.7) uyuşmazsa kütüphane bırakılır.
  - Yükleme başarısızsa kodlayıcı "Unable to create encoder" ile açılmaz; ffmpeg'in geri kalanı etkilenmez.
- **Derleme önbelleği:** Tarif, ara katman kaynağının SHA-256'sını içerir. Eski statik derleme önbellekte kalsa bile geçerli sayılmaz.
- **Doğrulama (2026-12-21):**
  - Yeni ikilide `DT_NEEDED`'de OpenH264 yok, Cisco kod izi yok.
  - Bileşensiz VP9 çalışıyor; libopenh264 temiz hata veriyor.
  - Cisco 2.7.0 ile H.264 High, 50/50 kare.
  - Bozuk ELF ve yol verilmesi reddediliyor.

### 3.2 Resmi bileşen manifesti (kodda sabit)

| Alan | Değer |
|---|---|
| Sürüm | 2.7.0 (tag `v2.7.0`, `1bca62311e447fd9c39fc93de2c4b96cd5ce971c`) |
| URL (Linux x86_64) | `https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2` |
| `.bz2` boyutu / SHA-256 | 628667 B / `44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980` (Debian 2.7.0+dfsg-1 ile bağımsız aynı) |
| `.so` boyutu / SHA-256 | 1701040 B / `1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3` (Cisco `.signed.sha256.txt` ile aynı) |
| SONAME | `libopenh264.so.8` |
| Gereken sistem kütüphaneleri | glibc ≥ 2.27, `libstdc++.so.6`, `libgcc_s.so.1` |
| Zorunlu metin | `OpenH264 Video Codec provided by Cisco Systems, Inc.` |
| Lisans | https://www.openh264.org/BINARY_LICENSE.txt (tam metin uygulamada gösterilir) |
| Windows (ileride) | `https://ciscobinary.openh264.org/openh264-2.7.0-win64.dll.bz2`, `.bz2` `7073fda5…b37c`, `.dll` `0ef5e7f3…c288` (Authenticode imzalı, Windows'ta ayrıca doğrulanacak) |

Linux ikilisi için Cisco imza yayımlamıyor. Güven kaynağı, iki ayrı kanaldan doğrulanıp koda gömülmüş SHA-256 değerleri:
- `.so` için Cisco'nun hash dosyası;
- `.bz2` için Debian'ın bağımsız sabiti.

İndirilen dosyayla aynı kanaldan gelen bir özet tek başına kanıt sayılmaz; çalışma anında hash dosyası **indirilmez**.

### 3.3 Bileşen deposu ve yaşam döngüsü (uygulama, `src-tauri`)

- **Konum:** `<veri dizini>/components/openh264/`, kullanıcıya özel, mod 0700. Linux'ta `$XDG_DATA_HOME/pathfinder/…`, Windows'ta ileride `%LOCALAPPDATA%\Pathfinder\…`.
  - Kurulu dosya `libopenh264-2.7.0-linux64.8.so`, baytları değiştirilmeden, mod 0600.
  - Yanında `installed.json`: sürüm, SHA-256, kurulum zamanı.
  - AppImage bağlama dizinine ya da sistem dizinlerine yazılmaz; sudo gerekmez.
- **Etkinlik:** `Settings.openh264Enabled`, varsayılan `false`.
  - Kullanıcı indirip kurunca `true` olur.
  - Kullanıcı kapatabilir; açılışta ya da onarım sırasında kendiliğinden açılmaz.
- **Durumlar (uygulanan):** `openh264_status` → `{ state, enabled, version, availableVersion, lastError }`.
  - `state`: `notInstalled`, `downloading` (bu ya da başka bir uygulama örneği kilidi tutuyor), `installed`, `broken`, `unsupported` (Linux x86_64 dışı).
  - `enabled`: ayardaki anahtar.
  - `lastError`: bu oturumdaki son indirme hatasının kodu.
  - Doğrulama ve kurulum ayrı durum olarak bildirilmez; ilerleme 0,9'dan 1'e o adımlarda gider.
  - `broken`: kurulu dosyanın boyutu ya da SHA-256'sı tutmuyor, dosya sembolik bağ, ya da `installed.json` var ama dosya yok. Hash her durum sorgusunda yeniden hesaplanır (1,7 MB, ucuz).
  - Bozuk bileşen kendiliğinden yeniden **indirilmez**; kullanıcıya "Yeniden indir" sunulur.
- **İndirme:** Yalnızca kullanıcı "Cisco'dan indir" deyip onay penceresini kabul edince başlar. Ayrı bir alt süreçte (`pathfinder --pf-component openh264`) çalışır; ana süreç ve dönüştürme işçisi ağa hiç çıkmaz.
  - **Bağlantı kuralları:** HTTPS zorunlu, sertifika doğrulanır, yalnızca `ciscobinary.openh264.org`. Yönlendirme kabul edilmez (gözlemlenen zincirde yönlendirme yok); kullanıcı adı/parola içeren ya da kullanıcı kontrollü URL yok.
  - **Sınırlar:** Boyut üst sınırı (sıkıştırılmış 2 MiB, açılmış 4 MiB) ve zaman aşımı var.
  - **Gönderilen veri:** İstekte kullanıcıya ait hiçbir veri yok; varsayılan HTTP başlıkları dışında bir şey gönderilmez. Cisco/CDN IP adresini görür (gizlilik belgesinde yazılır).
- **Doğrulama ve kurulum** (`components/openh264.rs::install`):
  1. `.bz2` **bellekte** toplanır (en çok 2 MiB; `Content-Length` daha büyükse okumaya hiç başlanmaz). Diske hiç doğrulanmamış bayt yazılmaz. Boyutu ve SHA-256'sı denetlenir.
  2. Bellekte açılır (çıktı en çok 4 MiB; bz2 bombası `tooLarge`). Açılmış boyut ve SHA-256 denetlenir.
  3. Geçici dosyaya (`.pathfinder-component-<pid>-<n>.tmp`, aynı dizin, 0600) yazılır, fsync edilir, `rename` ile atomik kurulur, dizin fsync edilir, sonra `installed.json` aynı yolla yazılır.
  4. Yarıda kalırsa eski sağlam sürüm korunur.
  5. Aynı anda iki indirme `.pathfinder-component.lock` üzerindeki `flock` (`File::try_lock`) ile engellenir; bu, iki uygulama örneği arasında da geçerli (`busy`). Kilit alt süreçtedir, süreç ölünce çekirdek bırakır.
  6. İptalde ana süreç alt süreci öldürür ve o PID'in geçici dosyalarını siler. Açılışta, kilit boşsa, bileşen dizinindeki kendi adlarımızı taşıyan düzenli dosyalar silinir; başka dosyaya, dizine ya da sembolik bağa dokunulmaz.
- **Kaldırma:** Yalnızca bileşen dizinindeki kendi dosyalarımız (kurulu dosya, `installed.json`, geçici dosyalar) silinir; kilit dosyası kalır. Sembolik bağ izlenmez: dizin ya da dosyalardan biri sembolik bağsa hiçbir şey silinmez (`unsafePath`). Çalışan dönüşüm varsa (`Openh264Runtime::uses` sayacı) `inUse`, indirme sürüyorsa `busy`. Kaldırma anahtarı da kapatır.
- **Ayar:** `openh264Enabled` yalnızca `openh264_set_enabled` (açmak için kurulu olmalı), başarılı indirme ve kaldırma ile değişir; genel `save_settings` bu alanı korur.
- **Dönüşüm tarafı için API:** `components::openh264::usable_path(data_dir, &settings)` yalnızca platform destekliyse, anahtar açıksa ve kurulu dosya sağlamsa yolu döner; dönüşüm süresince `state.openh264.uses.acquire()` tutulur.
- **Komutlar:** `openh264_status`, `openh264_download` (ilerleme kanalı), `openh264_cancel`, `openh264_set_enabled`, `openh264_remove`, `openh264_license` (`src-tauri/licenses/openh264-BINARY_LICENSE.txt`, derlemede gömülü). Bağımlılıklar: `docs/openh264/bagimliliklar.md`.

### 3.4 Dönüşümde kullanım (motor `pf-convert` + işçi)

- Uygulama, bileşen kurulu **ve** etkin ise işçi işine kurulu dosyanın yolunu koyar (`Job::Convert.openh264`).
- İşçi ikiliyi okur, **mühürlü memfd**'ye kopyalar (`F_SEAL_WRITE|SHRINK|GROW|SEAL`) ve SHA-256'yı memfd'nin içeriği üzerinde denetler. Böylece denetimle yükleme arasında dosya değiştirilemez, dönüşüm sürerken bileşen silinse bile çalışan iş etkilenmez.
  - Tutmazsa iş `h264Broken` ile biter. Sembolik bağ, normal olmayan dosya ve `SO_SIZE`'tan büyük dosya da reddedilir (en çok `SO_SIZE + 1` bayt okunur).
  - İşçi bileşeni yalnızca H.264'e çıkabilen hedeflerde (MP4/MOV/MKV) yükler; resim, ses ve diğer video işleri yola bakmaz, bozuk bileşen onları bozmaz.
  - memfd yalnızca libopenh264 kullanan ffmpeg çağrısına devredilir: `PF_OPENH264_FD`, CLOEXEC kaldırılarak. Diğer bütün ffmpeg çağrılarında `PF_OPENH264_FD` ortamdan silinir.
  - Bileşen verildiği hâlde ffmpeg libopenh264'ü açamazsa ("Unable to create encoder", ara katmanın `pf-openh264:` iletisi) hata `h264Broken` olur.
  - Kod: `crates/pf-convert/src/openh264.rs` (manifest + `H264Codec::load`), `video/ffmpeg.rs` (devretme), `video/mod.rs` (rota kararı), `src-tauri/src/worker.rs` (`Job::Convert.openh264`).
- **H.264 CPU kodlaması gereken rota ve bileşen yok ya da kapalıysa:** ffmpeg hiç çalıştırılmadan `needsH264` hatası verilir. Yarım çıktı ve geçici dosya kalmaz, kaynağa dokunulmaz.
- **GPU yolu** (NVENC/VAAPI/Vulkan) bileşene bağlı değil. GPU başarısız olursa:
  - bileşen kurulu ve etkinse CPU'ya döner;
  - değilse `needsH264` verir.

  Döngü yok: tek GPU denemesi, sonra tek CPU denemesi.
- **GPU dolu (rc4, DSK-007).** Donanımda aynı anda tek video kodlanır; yuva `$XDG_RUNTIME_DIR/pathfinder-h264.lock` kilididir ve bütün uygulama örnekleri onu paylaşır. "Dolu" artık "GPU yok" sayılmaz:

  | Durum | Bileşen yok | Bileşen kurulu ve açık |
  |---|---|---|
  | Yuva dolu | Sıra bekler, kendiliğinden devam eder | Beklemeden CPU |
  | Yuvanın sahibi 180 sn hiç ilerlemedi | `gpuBusy` | Beklemeden CPU |
  | Kilit dosyası açılamıyor | `gpuLock` | CPU |
  | Kart yok ya da ayar kapalı | `needsH264` | CPU |
  | Gerçek kodlama hatası | `needsH264` | CPU |

  - Sıra ana süreçtedir (`src-tauri/src/gpu_queue.rs`). Bekleyen işin işçi süreci, geçici dosyası ve işlemci izni yoktur.
  - Sırası gelen iş başlamadan önce yeniden izin alır; etkin iş sınırı (ayar + en çok 1) değişmedi.
  - `gpuStarted` yalnızca kodlama denemesi başlarken, `gpuWaiting` yalnızca beklerken gelir. Bekleme bildirimi işçinin sessizlik sınırını (120 sn) sıfırlar.
  - Yuva sahibi ilerledikçe kilit dosyasının değişiklik zamanını yeniler; bekleyen, canlı sahibi donmuş olandan bununla ayırır.
  - Kart ilk açılışta başka bir örnek tarafından tutuluyorsa sonuç önbelleğe alınmaz, sonra yeniden sınanır.
  - Sınırlar: rc3 ve öncesi bu işareti yazmaz, onu bekleyen rc4 işi en geç 180 sn sonra `gpuBusy` verir. Ayrı uygulama örnekleri arasında geliş sırası garanti edilmez.
- **Etkilenmeyen rotalar:** H.264 kodlaması gerekmeyen her şey. Resim, PDF, ses, videodan ses, WebM (VP9), GIF, MKV/MOV/MP4 akış kopyası, AVI (MPEG-4), küçük resimler (kare çıkarma).

### 3.5 Arayüz

- **Ayarlar → "İsteğe bağlı bileşenler" → "H.264 video desteği":**
  - durum ve sürüm;
  - "Cisco'dan indir" (onay penceresi), ilerleme ve iptal;
  - Açık/Kapalı anahtarı ve yanında zorunlu metin;
  - "Lisans bilgileri" (BINARY_LICENSE tam metni);
  - "Bileşeni kaldır" (onaylı).
- **Dönüşüm `needsH264` ile biterse:** Satır "bileşen gerekiyor" olarak işaretlenir. Toplu işte **tek** bir pencere çıkar: Vazgeç / Diğer biçimler / İndir (kapalıysa Aç). Kurulum başarılı olursa bekleyen satırlar kendiliğinden yeniden kuyruğa girer; kullanıcının iptal ettikleri girmez.
- **Lisans bilgileri:** Bileşenin lisans metni Ayarlar → Hakkında / Lisanslar altında da bulunur (BINARY_LICENSE koşul 4).
- **Uygulanan (2026-12-21, dal `oh-arayuz`):**
  - Kod: `src/features/components/` (`openh264.ts` ortak durum, `Openh264Settings.tsx`, `Openh264Dialogs.tsx` onay/lisans/kaldırma, `NeedsH264Dialog.tsx`, `useNeedsH264.ts`), genel pencere `src/ui/Dialog.tsx`. Metinler `openh264.*` ve `components.title`.
  - Bileşen durumu uygulama düzeyinde bir kez tutulur; Ayarlar ve dönüşüm penceresi aynı indirmeyi görür. `openh264_status` yalnızca Ayarlar açılınca ve `needsH264` penceresi açılırken çağrılır; `openh264_download` yalnızca onay penceresindeki "İndir" ile. Açılışta hiçbir bileşen çağrısı yok.
  - Onay penceresinde odak "Vazgeç"te başlar; Vazgeç, Escape ve dış tıklama hiçbir şey başlatmaz. Yeniden deneme de onaydan geçer. Boyut `628 667` bayttan "0,6 MB" olarak gösterilir.
  - Hatalar `openh264.errors.<kod>` ile, `Openh264Error`'ın her değeri için iki dilde (eksik kod derlemeyi durdurur). `cancelled` hata gibi değil, bilgi olarak gösterilir.
  - Ana ekranda uyarı yok. `needsH264` penceresi: Vazgeç / Diğer biçimler / İndir; bileşen kurulu ama kapalıysa "Aç", bozuksa "Yeniden indir", zaten açıksa "Yeniden dönüştür". Pencere kapanınca o ana kadar başlamış işlerin `needsH264`'ü pencereyi yeniden açmaz; kişinin yeni başlattığı dönüşüm açar.
  - Kurulum ya da açma bu pencereden başarılı olursa `needsH264` ile bitmiş satırlar aynı hedefle yeniden kuyruğa girer; o sırada hâlâ süren işler de `needsH264` ile biterse kendiliğinden yeniden denenir. İptal edilen, kaldırılan ya da "Baştan başla" denen satırlar başlatılmaz. Ayarlar'dan yapılan kurulum satırları kendiliğinden başlatmaz.
  - Sahte arka uç (`npm run demo`): bileşen kurulu ve açık değilken H.264'e kodlama gereken işler (ör. `klip.webm` → MP4) `needsH264` verir; ağ yok.

## 4. Ağ sınırı

Ağ bağlantısı yalnızca bileşen indirme alt sürecinde açılır. Ana uygulama süreci, dönüştürme işçisi ve pf-ffmpeg (`--disable-network`, yalnızca `file`/`pipe`) ağsız kalır. Bunu strace testi ve paket doğrulaması denetler.

## 5. Windows (ileride)

- Ara katman `#ifdef _WIN32` ile `LoadLibraryW`'ye geçer. Dosya tanıtıcısı yerine doğrulanmış mutlak yol kullanılır: işçi dosyayı paylaşımsız açık tutar ve hash'i aynı tanıtıcıdan okur.
- Kurulum dizini `%LOCALAPPDATA%\Pathfinder\components\openh264\`.
- Authenticode `WinVerifyTrust` ek denetimi yapılır.
- DLL arama sırası kısıtlanır (`SetDefaultDllDirectories`).
