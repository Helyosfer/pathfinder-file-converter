//! OpenH264 bileşeni: Cisco'nun resmi ikilisinin sabit manifesti, doğrulanması, kurulumu,
//! durumu ve kaldırılması (`docs/OPENH264-ARCHITECTURE.md` §3.2–3.3).
//!
//! Konum: `<veri dizini>/components/openh264/` (mod 0700). İçinde yalnızca bizim adlarımız olur:
//! - `libopenh264-2.7.0-linux64.8.so`: Cisco'nun baytları, değiştirilmeden (mod 0600);
//! - `installed.json`: sürüm, SHA-256, kurulum zamanı;
//! - `.pathfinder-component.lock`: aynı anda iki kurulumu (iki uygulama örneği dahil) engelleyen
//!   `flock` kilidi;
//! - `.pathfinder-component-<pid>-<n>.tmp`: kurulum sırasındaki geçici dosyalar.
//!
//! Güven kaynağı koda gömülü iki SHA-256'dır (`.bz2` ve `.so`); sunucudaki hash dosyası
//! indirilmez. Doğrulanmamış hiçbir bayt diske kurulmaz: sıkıştırılmış dosya bellekte toplanır
//! (en çok 2 MiB), boyutu ve hash'i denetlenir, bellekte açılır (en çok 4 MiB), açılmış dosyanın
//! boyutu ve hash'i denetlenir, ancak ondan sonra geçici dosyaya yazılıp atomik olarak kurulur.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pf_store::Settings;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::net;

/// Cisco'nun lisans metni (BINARY_LICENSE.txt, v1.0), değiştirilmeden. Arayüz tam metni gösterir
/// (lisans koşulu 4).
pub const LICENSE: &str = include_str!("../../licenses/openh264-BINARY_LICENSE.txt");

/// Bileşenin açılıp kapatıldığı yerde gösterilmesi zorunlu metin (lisans koşulu 3).
pub const NOTICE: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";

/// Sıkıştırılmış dosyanın üst sınırı: sunucu daha büyüğünü gönderirse okuma durur.
pub const MAX_COMPRESSED: u64 = 2 * 1024 * 1024;
/// Açılmış dosyanın üst sınırı: bz2 bombası belleği dolduramaz.
pub const MAX_DECOMPRESSED: u64 = 4 * 1024 * 1024;

const INSTALLED_JSON: &str = "installed.json";
const LOCK_FILE: &str = ".pathfinder-component.lock";
const TEMP_PREFIX: &str = ".pathfinder-component-";
const TEMP_SUFFIX: &str = ".tmp";

/// Bir bileşen sürümünün koda gömülü tanımı. Alanların hepsi sabit; kullanıcıdan ya da ağdan
/// gelen hiçbir değer burada yer almaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Manifest {
    pub version: &'static str,
    /// Yalnızca `https://<host>/...`; yönlendirme izlenmez.
    pub url: &'static str,
    pub host: &'static str,
    /// Kurulu dosyanın adı (bileşen dizininde).
    pub file_name: &'static str,
    pub bz2_size: u64,
    /// Küçük harf onaltılık.
    pub bz2_sha256: &'static str,
    pub so_size: u64,
    pub so_sha256: &'static str,
}

/// Cisco OpenH264 2.7.0, Linux x86_64 (`docs/openh264/arastirma-2026-12-21.md`). `.bz2` hash'i
/// Debian 2.7.0+dfsg-1'in bağımsız sabitiyle, `.so` hash'i Cisco'nun `.signed.sha256.txt`'si ile
/// aynı.
pub const OFFICIAL: Manifest = Manifest {
    version: "2.7.0",
    url: "https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2",
    host: "ciscobinary.openh264.org",
    file_name: "libopenh264-2.7.0-linux64.8.so",
    bz2_size: 628_667,
    bz2_sha256: "44ad0dd2c5af2bac84d26f89f2eb4e268708b8739323d15d33837f7221ce4980",
    so_size: 1_701_040,
    so_sha256: "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3",
};

// Resmi dosyalar sınırların içinde olmalı (derleme anında denetlenir).
const _: () = assert!(OFFICIAL.bz2_size <= MAX_COMPRESSED && OFFICIAL.so_size <= MAX_DECOMPRESSED);

/// Bu platform için resmi ikili var mı. Şimdilik yalnızca Linux x86_64 (Windows ileride).
pub const fn supported() -> bool {
    cfg!(all(target_os = "linux", target_arch = "x86_64"))
}

/// Arayüze giden kısa hata kodları (`errors.<kod>`); yol ya da içerik taşımaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// Bağlantı kurulamadı, sunucu 200 dışında yanıt verdi ya da bağlantı koptu.
    Network,
    /// TLS el sıkışması ya da sertifika doğrulaması başarısız.
    Tls,
    Timeout,
    /// Sıkıştırılmış ya da açılmış dosya üst sınırı aştı.
    TooLarge,
    /// Boyut ya da SHA-256 tutmadı, ya da bz2 bozuk.
    HashMismatch,
    /// Başka bir kurulum (bu ya da başka bir uygulama örneğinde) sürüyor.
    Busy,
    Cancelled,
    Write,
    DiskFull,
    /// Bu platform için resmi ikili yok.
    Unsupported,
    /// Kaldırma: bileşeni kullanan bir dönüşüm sürüyor.
    InUse,
    /// Kaldırma ya da kurulum: bileşen yolu sembolik bağ ya da dizin değil.
    UnsafePath,
    /// Açma: bileşen kurulu değil (ya da bozuk).
    NotInstalled,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::Network => "network",
            ErrorCode::Tls => "tls",
            ErrorCode::Timeout => "timeout",
            ErrorCode::TooLarge => "tooLarge",
            ErrorCode::HashMismatch => "hashMismatch",
            ErrorCode::Busy => "busy",
            ErrorCode::Cancelled => "cancelled",
            ErrorCode::Write => "write",
            ErrorCode::DiskFull => "diskFull",
            ErrorCode::Unsupported => "unsupported",
            ErrorCode::InUse => "inUse",
            ErrorCode::UnsafePath => "unsafePath",
            ErrorCode::NotInstalled => "notInstalled",
            ErrorCode::Internal => "internal",
        }
    }
}

/// Yazma hatalarının kodu: disk doluysa `diskFull`, değilse `write`.
pub fn io_code(e: &io::Error) -> ErrorCode {
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => ErrorCode::DiskFull,
        _ => ErrorCode::Write,
    }
}

/// Ağ erişimi. Gerçeği `net::RealFetch` (yalnızca alt süreçte); testler sahte yanıt verir.
pub trait Fetch {
    /// `url`'nin gövdesini okuyucu olarak, biliniyorsa `Content-Length` ile döner. Okuma
    /// hataları `net::classify_io` ile koda çevrilir.
    fn get(&self, url: &str) -> Result<(Box<dyn Read + '_>, Option<u64>), ErrorCode>;
}

/// `installed.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub sha256: String,
    /// Unix saniyesi.
    pub installed_at: u64,
}

/// Arayüzün gördüğü durum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    NotInstalled,
    Downloading,
    Installed,
    /// Dosya var ama hash'i ya da boyutu tutmuyor, sembolik bağ ya da eksik. Kendiliğinden
    /// yeniden indirilmez; kullanıcıya "Yeniden indir" sunulur.
    Broken,
    /// Bu platform için resmi ikili yok.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: State,
    /// Ayarlardaki anahtar (`Settings::openh264_enabled`). Kullanılabilmesi için ayrıca kurulu
    /// ve sağlam olmalı (`usable_path`).
    pub enabled: bool,
    /// Kurulu sürüm; kurulu değilse `None`.
    pub version: Option<String>,
    /// İndirilecek (koda gömülü) sürüm.
    pub available_version: &'static str,
    /// Bu oturumdaki son indirme hatası; başarılı indirmede silinir.
    pub last_error: Option<ErrorCode>,
}

/// Bileşen dizini: `<veri dizini>/components/openh264`.
pub fn component_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("components").join("openh264")
}

/// Dönüşümlerin kullanacağı dosya: yalnızca platform destekliyse, ayarlarda açıksa ve kurulu
/// dosya sağlamsa (boyut + SHA-256, her çağrıda yeniden; 1,7 MB'ın hash'i ucuz). Sembolik bağ
/// kabul edilmez.
pub fn usable_path(data_dir: &Path, settings: &Settings) -> Option<PathBuf> {
    usable_path_with(data_dir, settings, &OFFICIAL)
}

/// `usable_path`'in manifest alan hâli (testler deneme manifestiyle çağırır).
pub fn usable_path_with(data_dir: &Path, settings: &Settings, m: &Manifest) -> Option<PathBuf> {
    if !supported() || !settings.openh264_enabled {
        return None;
    }
    let dir = component_dir(data_dir);
    match inspect(&dir, m) {
        OnDisk::Installed(_) => Some(dir.join(m.file_name)),
        OnDisk::NotInstalled | OnDisk::Broken => None,
    }
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

/// Diskteki durum (indirme süreci hesaba katılmadan).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OnDisk {
    NotInstalled,
    /// Kurulu dosya sağlam. `installed.json` okunamadıysa `None` (yalnızca bilgi taşır).
    Installed(Option<Installed>),
    Broken,
}

/// Bileşen dizinini okur ve kurulu dosyayı doğrular. Dizin yoksa hiçbir şey oluşturmaz.
pub fn inspect(dir: &Path, m: &Manifest) -> OnDisk {
    let exists = |p: &Path| fs::symlink_metadata(p).is_ok();
    let so = dir.join(m.file_name);
    if !exists(&so) && !exists(&dir.join(INSTALLED_JSON)) {
        return OnDisk::NotInstalled;
    }
    if !real_dir(dir) || !library_ok(&so, m) {
        return OnDisk::Broken;
    }
    OnDisk::Installed(read_installed(dir, m))
}

/// Sembolik bağ olmayan gerçek bir dizin mi.
fn real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|md| md.file_type().is_dir())
}

/// Sembolik bağ izlemeden okumak için açar (yol değiştirilmişse açılmaz).
fn open_nofollow(p: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    let f = o.open(p)?;
    if !f.metadata()?.is_file() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(f)
}

/// Kurulu dosya düzenli bir dosya mı, boyutu ve SHA-256'sı tutuyor mu.
fn library_ok(p: &Path, m: &Manifest) -> bool {
    let Ok(f) = open_nofollow(p) else {
        return false;
    };
    let mut h = Sha256::new();
    let mut n = 0u64;
    let mut r = f.take(m.so_size + 1);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(k) => {
                n += k as u64;
                h.update(&buf[..k]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    n == m.so_size && hex(&h.finalize()) == m.so_sha256
}

fn read_installed(dir: &Path, m: &Manifest) -> Option<Installed> {
    let mut b = Vec::new();
    open_nofollow(&dir.join(INSTALLED_JSON))
        .ok()?
        .take(64 * 1024)
        .read_to_end(&mut b)
        .ok()?;
    serde_json::from_slice::<Installed>(&b)
        .ok()
        .filter(|i| i.version == m.version)
}

/// Ayarlar ve süren indirme bilgisiyle arayüzün gördüğü durum. Ağa çıkmaz, bir şey oluşturmaz.
pub fn status(
    data_dir: Option<&Path>,
    m: &Manifest,
    enabled: bool,
    downloading: bool,
    last_error: Option<ErrorCode>,
) -> Status {
    let dir = data_dir.map(component_dir);
    let mut s = Status {
        state: State::NotInstalled,
        enabled,
        version: None,
        available_version: m.version,
        last_error,
    };
    match dir.as_deref().map(|d| inspect(d, m)) {
        Some(OnDisk::Installed(json)) => {
            s.state = State::Installed;
            s.version = Some(json.map_or_else(|| m.version.to_string(), |j| j.version));
        }
        Some(OnDisk::Broken) => s.state = State::Broken,
        Some(OnDisk::NotInstalled) | None => {}
    }
    if downloading || dir.as_deref().is_some_and(lock_held) {
        s.state = State::Downloading;
    }
    s
}

/// Kurulum kilidi: `flock` (`File::try_lock`), süreç ölünce çekirdek bırakır.
pub struct InstallLock(#[allow(dead_code)] File);

impl InstallLock {
    /// Kilidi almayı dener; başka biri tutuyorsa kısa bir süre (durum sorgusunun anlık paylaşımlı
    /// kilidi geçsin diye) yeniden dener, sonra `Busy`.
    pub fn try_acquire(dir: &Path) -> Result<InstallLock, ErrorCode> {
        Self::try_acquire_with(dir, 10)
    }

    fn try_acquire_with(dir: &Path, attempts: u32) -> Result<InstallLock, ErrorCode> {
        let mut o = OpenOptions::new();
        o.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let f = o.open(dir.join(LOCK_FILE)).map_err(|e| {
            if fs::symlink_metadata(dir.join(LOCK_FILE)).is_ok_and(|m| m.file_type().is_symlink()) {
                ErrorCode::UnsafePath
            } else {
                io_code(&e)
            }
        })?;
        for i in 0..attempts {
            match f.try_lock() {
                Ok(()) => return Ok(InstallLock(f)),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if i + 1 < attempts {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(io_code(&e)),
            }
        }
        Err(ErrorCode::Busy)
    }
}

/// Kilit başka biri (başka bir uygulama örneği ya da alt süreç) tarafından tutuluyor mu.
/// Dizin ya da kilit dosyası yoksa hiçbir şey oluşturmadan `false`. Paylaşımlı kilitle yoklar.
pub fn lock_held(dir: &Path) -> bool {
    let Ok(f) = open_nofollow(&dir.join(LOCK_FILE)) else {
        return false;
    };
    matches!(f.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock))
}

/// Bileşen dizinini (ve üstündeki `components`'i) yoksa 0700 oluşturur. İkisi de gerçek dizin
/// olmalı: sembolik bağsa `UnsafePath`.
fn prepare_dir(dir: &Path) -> Result<(), ErrorCode> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir).map_err(|e| io_code(&e))?;
    for d in [dir.parent(), Some(dir)].into_iter().flatten() {
        let md = fs::symlink_metadata(d).map_err(|e| io_code(&e))?;
        if md.file_type().is_symlink() {
            return Err(ErrorCode::UnsafePath);
        }
        if !md.is_dir() {
            return Err(ErrorCode::Write);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| io_code(&e))?;
    }
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), ErrorCode> {
    if cancel.load(Ordering::Relaxed) {
        Err(ErrorCode::Cancelled)
    } else {
        Ok(())
    }
}

/// İndirir, doğrular ve kurar. `progress` 0–1 arası. Hata olursa ya da iptal edilirse geçici
/// dosya kalmaz ve önceki sağlam kurulum olduğu gibi durur. Sıra: adres denetimi → dizin →
/// kilit → indirme (bellekte, ≤ 2 MiB) → `.bz2` boyut + SHA-256 → bellekte açma (≤ 4 MiB) →
/// `.so` boyut + SHA-256 → geçici dosya + fsync → `rename` → dizin fsync → `installed.json`.
pub fn install(
    dir: &Path,
    m: &Manifest,
    fetch: &dyn Fetch,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Installed, ErrorCode> {
    net::check_url(m.url, &net::Policy::pinned(m.host))?;
    prepare_dir(dir)?;
    let _lock = InstallLock::try_acquire(dir)?;
    progress(0.0);

    let compressed = download(m, fetch, cancel, progress)?;
    verify(&compressed, m.bz2_size, m.bz2_sha256)?;
    let so = decompress(&compressed)?;
    drop(compressed);
    verify(&so, m.so_size, m.so_sha256)?;
    progress(0.95);
    check_cancel(cancel)?;

    let installed = Installed {
        version: m.version.to_string(),
        sha256: m.so_sha256.to_string(),
        installed_at: crate::now(),
    };
    let json = serde_json::to_vec_pretty(&installed).map_err(|_| ErrorCode::Internal)?;
    write_atomic(dir, m.file_name, &so, cancel)?;
    // Kütüphane yerinde: bundan sonra iptal edilmez, kayıt da yazılır.
    write_atomic(dir, INSTALLED_JSON, &json, &AtomicBool::new(false))?;
    progress(1.0);
    Ok(installed)
}

/// Gövdeyi belleğe okur; `MAX_COMPRESSED`'ı aşarsa durur. İlerleme 0–0,9.
fn download(
    m: &Manifest,
    fetch: &dyn Fetch,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<u8>, ErrorCode> {
    let (mut r, len) = fetch.get(m.url)?;
    if len.is_some_and(|l| l > MAX_COMPRESSED) {
        return Err(ErrorCode::TooLarge);
    }
    let mut buf = Vec::with_capacity(m.bz2_size.min(MAX_COMPRESSED) as usize);
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let n = match r.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(net::classify_io(&e)),
        };
        if (buf.len() + n) as u64 > MAX_COMPRESSED {
            return Err(ErrorCode::TooLarge);
        }
        buf.extend_from_slice(&chunk[..n]);
        let frac = buf.len() as f64 / m.bz2_size.max(1) as f64;
        progress((frac.min(1.0) * 0.9) as f32);
    }
    check_cancel(cancel)?;
    Ok(buf)
}

fn verify(b: &[u8], size: u64, sha256: &str) -> Result<(), ErrorCode> {
    if b.len() as u64 != size || hex(&Sha256::digest(b)) != sha256 {
        return Err(ErrorCode::HashMismatch);
    }
    Ok(())
}

/// bz2'yi bellekte açar; `MAX_DECOMPRESSED`'ı aşan çıktı (bz2 bombası) `TooLarge`, bozuk akış
/// `HashMismatch`.
fn decompress(compressed: &[u8]) -> Result<Vec<u8>, ErrorCode> {
    let mut out = Vec::new();
    bzip2::read::BzDecoder::new(compressed)
        .take(MAX_DECOMPRESSED + 1)
        .read_to_end(&mut out)
        .map_err(|_| ErrorCode::HashMismatch)?;
    if out.len() as u64 > MAX_DECOMPRESSED {
        return Err(ErrorCode::TooLarge);
    }
    Ok(out)
}

/// `dir/name`'i aynı dizindeki geçici dosya + fsync + `rename` + dizin fsync ile yazar. Hata ya
/// da iptalde geçici dosya silinir, var olan dosya değişmez.
fn write_atomic(
    dir: &Path,
    name: &str,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(), ErrorCode> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(
        "{TEMP_PREFIX}{}-{n}{TEMP_SUFFIX}",
        std::process::id()
    ));
    let res = (|| {
        let mut o = OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp).map_err(|e| io_code(&e))?;
        f.write_all(bytes).map_err(|e| io_code(&e))?;
        f.sync_all().map_err(|e| io_code(&e))?;
        drop(f);
        check_cancel(cancel)?;
        // `rename` hedefteki sembolik bağı izlemez, onun yerine geçer.
        fs::rename(&tmp, dir.join(name)).map_err(|e| io_code(&e))?;
        sync_dir(dir).map_err(|e| io_code(&e))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

/// `.pathfinder-component-<pid>-<n>.tmp` ise `pid`.
fn our_temp(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(TEMP_PREFIX)?.strip_suffix(TEMP_SUFFIX)?;
    let (pid, n) = rest.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(pid) || !digits(n) {
        return None;
    }
    pid.parse().ok()
}

/// `dir`'deki, `keep` ile seçilen kendi geçici dosyalarımız (yalnızca düzenli dosyalar;
/// sembolik bağ ve dizinler alınmaz).
fn our_temps(dir: &Path, keep: impl Fn(u32) -> bool) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| e.file_name().to_str().and_then(our_temp).is_some_and(&keep))
        .map(|e| e.path())
        .collect()
}

/// Açılışta: kilidi kimse tutmuyorsa yarım kalmış kendi geçici dosyalarımızı siler. Başka
/// hiçbir dosyaya dokunmaz; dizin yoksa hiçbir şey oluşturmaz. Silinen dosya sayısını döner.
pub fn sweep_stale(dir: &Path) -> usize {
    if !real_dir(dir) {
        return 0;
    }
    let Ok(_lock) = InstallLock::try_acquire_with(dir, 1) else {
        return 0;
    };
    our_temps(dir, |_| true)
        .into_iter()
        .filter(|p| fs::remove_file(p).is_ok())
        .count()
}

/// Öldürülen alt sürecin (`pid`) geçici dosyalarını siler.
pub fn remove_temps_of(dir: &Path, pid: u32) {
    if !real_dir(dir) {
        return;
    }
    for p in our_temps(dir, |p| p == pid) {
        let _ = fs::remove_file(p);
    }
}

/// Bileşeni kullanan dönüşümlerin sayacı. Dönüşüm tarafı `acquire` ile alır, iş bitince
/// bekçi düşer. Kaldırma, sayaç sıfır değilse reddedilir; kaldırma sürerken yeni kullanım
/// başlayamaz (sayaç kilidi kaldırma boyunca tutulur).
#[derive(Debug, Default)]
pub struct UseCounter(Mutex<usize>);

/// `UseCounter::acquire`'ın bekçisi; düşünce sayaç azalır.
#[derive(Debug)]
pub struct UseGuard(Arc<UseCounter>);

impl UseCounter {
    pub fn acquire(self: &Arc<Self>) -> UseGuard {
        *crate::lock(&self.0) += 1;
        UseGuard(self.clone())
    }

    pub fn count(&self) -> usize {
        *crate::lock(&self.0)
    }

    /// Sayaç sıfırsa `f`'yi sayaç kilitliyken çalıştırır (bu arada yeni kullanım başlamaz).
    fn exclusive<T>(&self, f: impl FnOnce() -> Result<T, ErrorCode>) -> Result<T, ErrorCode> {
        let g = crate::lock(&self.0);
        if *g > 0 {
            return Err(ErrorCode::InUse);
        }
        let r = f();
        drop(g);
        r
    }
}

impl Drop for UseGuard {
    fn drop(&mut self) {
        let mut g = crate::lock(&self.0 .0);
        *g = g.saturating_sub(1);
    }
}

/// Bileşeni kaldırır: yalnızca bileşen dizinindeki kendi dosyalarımızı (kurulu dosya,
/// `installed.json`, geçici dosyalar) siler; kilit dosyası ve dizin kalır. Sembolik bağ
/// izlenmez: dizin ya da dosyalardan biri sembolik bağsa hiçbir şey silinmeden `UnsafePath`.
/// Kurulum sürüyorsa `Busy`, bileşeni kullanan dönüşüm varsa `InUse`.
pub fn remove(dir: &Path, m: &Manifest, uses: &UseCounter) -> Result<(), ErrorCode> {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_code(&e)),
        Ok(md) if !md.file_type().is_dir() => return Err(ErrorCode::UnsafePath),
        Ok(_) => {}
    }
    if dir
        .parent()
        .is_some_and(|p| fs::symlink_metadata(p).is_ok_and(|md| !md.file_type().is_dir()))
    {
        return Err(ErrorCode::UnsafePath);
    }
    let _lock = InstallLock::try_acquire(dir)?;
    uses.exclusive(|| {
        let mut victims = Vec::new();
        for name in [m.file_name, INSTALLED_JSON] {
            let p = dir.join(name);
            match fs::symlink_metadata(&p) {
                Ok(md) if md.file_type().is_file() => victims.push(p),
                Ok(_) => return Err(ErrorCode::UnsafePath),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_code(&e)),
            }
        }
        victims.extend(our_temps(dir, |_| true));
        for p in victims {
            fs::remove_file(p).map_err(|e| io_code(&e))?;
        }
        sync_dir(dir).map_err(|e| io_code(&e))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::AtomicUsize;

    fn sha_hex(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    pub(crate) fn bz2(data: &[u8]) -> Vec<u8> {
        let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    /// Sahte "kütüphane": ELF değil, sıkışmayan sözde rastgele baytlar (bz2'si de ~200 KB olsun,
    /// akış ortasındaki iptal ve kopma denenebilsin).
    pub(crate) fn fake_so(seed: u8) -> Vec<u8> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64 ^ u64::from(seed);
        (0..200_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    /// `so` içeriği ve gönderilecek `.bz2` için hash'leri hesaplanmış deneme manifesti.
    pub(crate) fn manifest_for(so: &[u8], compressed: &[u8]) -> Manifest {
        Manifest {
            version: "9.9.9",
            url: "https://ciscobinary.openh264.org/libopenh264-9.9.9-linux64.8.so.bz2",
            host: "ciscobinary.openh264.org",
            file_name: "libopenh264-9.9.9-linux64.8.so",
            bz2_size: compressed.len() as u64,
            bz2_sha256: leak(sha_hex(compressed)),
            so_size: so.len() as u64,
            so_sha256: leak(sha_hex(so)),
        }
    }

    /// Sahte ağ: verilen gövdeyi verilen `Content-Length` ile döner, çağrıları sayar.
    pub(crate) struct FakeFetch {
        pub body: Vec<u8>,
        pub length: Option<u64>,
        pub calls: AtomicUsize,
        /// Bu kadar bayt okununca `cancel` bayrağını kaldırır.
        pub cancel_after: Option<(usize, &'static AtomicBool)>,
        /// Bu kadar bayttan sonra okuma hatası (bağlantı koptu).
        pub fail_after: Option<(usize, io::ErrorKind)>,
    }

    impl FakeFetch {
        pub(crate) fn new(body: Vec<u8>) -> Self {
            let length = Some(body.len() as u64);
            FakeFetch {
                body,
                length,
                calls: AtomicUsize::new(0),
                cancel_after: None,
                fail_after: None,
            }
        }
    }

    struct FakeReader<'a> {
        inner: Cursor<&'a [u8]>,
        read: usize,
        cancel_after: Option<(usize, &'static AtomicBool)>,
        fail_after: Option<(usize, io::ErrorKind)>,
    }

    impl Read for FakeReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some((n, kind)) = self.fail_after {
                if self.read >= n {
                    return Err(io::Error::from(kind));
                }
            }
            if let Some((n, flag)) = self.cancel_after {
                if self.read >= n {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            // Küçük parçalar: ilerleme ve iptal birkaç kez denetlensin.
            let max = buf.len().min(4096);
            let got = self.inner.read(&mut buf[..max])?;
            self.read += got;
            Ok(got)
        }
    }

    impl Fetch for FakeFetch {
        fn get(&self, _url: &str) -> Result<(Box<dyn Read + '_>, Option<u64>), ErrorCode> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Ok((
                Box::new(FakeReader {
                    inner: Cursor::new(&self.body),
                    read: 0,
                    cancel_after: self.cancel_after,
                    fail_after: self.fail_after,
                }),
                self.length,
            ))
        }
    }

    /// Hiç çağrılmaması gereken ağ.
    struct NoNetwork;
    impl Fetch for NoNetwork {
        fn get(&self, _url: &str) -> Result<(Box<dyn Read + '_>, Option<u64>), ErrorCode> {
            panic!("ağa çıkılmamalıydı");
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    fn temps(dir: &Path) -> Vec<String> {
        names(dir)
            .into_iter()
            .filter(|n| n.starts_with(TEMP_PREFIX) && n.ends_with(TEMP_SUFFIX))
            .collect()
    }

    fn no_cancel() -> &'static AtomicBool {
        Box::leak(Box::new(AtomicBool::new(false)))
    }

    fn run(dir: &Path, m: &Manifest, f: &dyn Fetch) -> Result<Installed, ErrorCode> {
        install(dir, m, f, no_cancel(), &mut |_| {})
    }

    /// Sağlam bir kurulum: (veri dizini, bileşen dizini, manifest, .so baytları).
    fn installed(seed: u8) -> (tempfile::TempDir, PathBuf, Manifest, Vec<u8>) {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        let so = fake_so(seed);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        run(&dir, &m, &FakeFetch::new(c)).unwrap();
        (t, dir, m, so)
    }

    fn enabled() -> Settings {
        Settings {
            openh264_enabled: true,
            ..Settings::default()
        }
    }

    #[test]
    fn official_manifest_is_pinned() {
        assert_eq!(OFFICIAL.version, "2.7.0");
        assert_eq!(
            OFFICIAL.url,
            "https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2"
        );
        assert_eq!(OFFICIAL.bz2_size, 628_667);
        assert_eq!(OFFICIAL.so_size, 1_701_040);
        for h in [OFFICIAL.bz2_sha256, OFFICIAL.so_sha256] {
            assert_eq!(h.len(), 64);
            assert!(h
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        }
        net::check_url(OFFICIAL.url, &net::Policy::pinned(OFFICIAL.host)).unwrap();
        assert!(LICENSE.contains("OpenH264 Video Codec provided by Cisco Systems, Inc."));
        assert!(LICENSE.contains("Any third-party software that makes use of the Cisco-provided binary must reproduce all of the above text"));
    }

    #[test]
    fn not_installed_by_default_and_no_network_touched() {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        assert_eq!(inspect(&dir, &OFFICIAL), OnDisk::NotInstalled);
        let s = status(Some(t.path()), &OFFICIAL, false, false, None);
        assert_eq!(s.state, State::NotInstalled);
        assert!(!s.enabled);
        assert_eq!(s.version, None);
        assert_eq!(s.available_version, "2.7.0");
        assert_eq!(usable_path(t.path(), &Settings::default()), None);
        assert_eq!(usable_path(t.path(), &enabled()), None);
        assert_eq!(sweep_stale(&dir), 0);
        assert!(!lock_held(&dir));
        // Durum sorgusu ve temizlik hiçbir şey oluşturmaz.
        assert!(names(t.path()).is_empty(), "{:?}", names(t.path()));
        // Veri dizini bilinmiyorsa da kurulu değil.
        assert_eq!(
            status(None, &OFFICIAL, false, false, None).state,
            State::NotInstalled
        );
        // `NoNetwork` yalnızca derlensin diye: durum yolunda `Fetch` hiç yok.
        let _ = NoNetwork;
    }

    #[test]
    fn correct_hashes_are_installed_privately() {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        let so = fake_so(1);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let fetch = FakeFetch::new(c);
        let mut seen = Vec::new();
        let got = install(&dir, &m, &fetch, no_cancel(), &mut |p| seen.push(p)).unwrap();
        assert_eq!(fetch.calls.load(Ordering::Relaxed), 1);
        assert_eq!(got.version, "9.9.9");
        assert_eq!(got.sha256, m.so_sha256);
        assert!(got.installed_at > 0);
        // Baytlar değiştirilmeden.
        assert_eq!(fs::read(dir.join(m.file_name)).unwrap(), so);
        let json: Installed =
            serde_json::from_slice(&fs::read(dir.join(INSTALLED_JSON)).unwrap()).unwrap();
        assert_eq!(json, got);
        assert_eq!(
            names(&dir),
            [LOCK_FILE, INSTALLED_JSON, m.file_name],
            "geçici dosya kalmamalı"
        );
        // İlerleme artan ve 1'de biter.
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
        assert_eq!(seen.last(), Some(&1.0));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir), 0o700);
            assert_eq!(mode(dir.parent().unwrap()), 0o700);
            assert_eq!(mode(&dir.join(m.file_name)), 0o600);
            assert_eq!(mode(&dir.join(INSTALLED_JSON)), 0o600);
        }
        assert_eq!(
            inspect(&dir, &m),
            OnDisk::Installed(Some(got.clone())),
            "kurulum yeniden okunur"
        );
    }

    /// Kötü veri: hiçbir şey kurulmaz, geçici dosya kalmaz.
    fn assert_rejected(m: &Manifest, fetch: &FakeFetch, want: ErrorCode) {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        assert_eq!(run(&dir, m, fetch), Err(want));
        assert!(!dir.join(m.file_name).exists());
        assert!(!dir.join(INSTALLED_JSON).exists());
        assert!(temps(&dir).is_empty(), "{:?}", names(&dir));
        assert_eq!(inspect(&dir, m), OnDisk::NotInstalled);
    }

    #[test]
    fn wrong_compressed_hash_is_rejected() {
        let so = fake_so(2);
        let c = bz2(&so);
        let mut m = manifest_for(&so, &c);
        m.bz2_sha256 = leak(sha_hex(b"baska"));
        assert_rejected(&m, &FakeFetch::new(c), ErrorCode::HashMismatch);
    }

    #[test]
    fn wrong_library_hash_is_rejected() {
        let so = fake_so(3);
        let c = bz2(&so);
        let mut m = manifest_for(&so, &c);
        m.so_sha256 = leak(sha_hex(b"baska"));
        assert_rejected(&m, &FakeFetch::new(c), ErrorCode::HashMismatch);
    }

    #[test]
    fn wrong_sizes_are_rejected() {
        let so = fake_so(4);
        let c = bz2(&so);
        let mut m = manifest_for(&so, &c);
        m.bz2_size += 1;
        assert_rejected(&m, &FakeFetch::new(c.clone()), ErrorCode::HashMismatch);
        let mut m = manifest_for(&so, &c);
        m.so_size -= 1;
        assert_rejected(&m, &FakeFetch::new(c), ErrorCode::HashMismatch);
    }

    #[test]
    fn truncated_bz2_is_rejected_even_when_its_hash_was_pinned() {
        let so = fake_so(5);
        let full = bz2(&so);
        let cut = full[..full.len() / 2].to_vec();
        // Manifest yarım dosyanın hash'ini taşısa bile (sunucu ele geçirilmiş gibi) açma tutmaz.
        let m = manifest_for(&so, &cut);
        assert_rejected(&m, &FakeFetch::new(cut), ErrorCode::HashMismatch);
    }

    #[test]
    fn garbage_is_rejected() {
        let so = fake_so(6);
        let garbage: Vec<u8> = (0..5000u32).map(|i| (i * 7 + 3) as u8).collect();
        let m = manifest_for(&so, &garbage);
        assert_rejected(
            &m,
            &FakeFetch::new(garbage.clone()),
            ErrorCode::HashMismatch,
        );
        // bz2 başlığıyla başlayan çöp de.
        let mut fake = b"BZh91AY&SY".to_vec();
        fake.extend_from_slice(&garbage);
        let m = manifest_for(&so, &fake);
        assert_rejected(&m, &FakeFetch::new(fake), ErrorCode::HashMismatch);
    }

    #[test]
    fn empty_body_is_rejected() {
        let so = fake_so(7);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        assert_rejected(&m, &FakeFetch::new(Vec::new()), ErrorCode::HashMismatch);
    }

    #[test]
    fn oversize_compressed_is_rejected_by_header_and_by_stream() {
        let so = fake_so(8);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        // Başlık sınırdan büyük: okumaya hiç başlanmaz.
        let mut f = FakeFetch::new(c.clone());
        f.length = Some(MAX_COMPRESSED + 1);
        assert_rejected(&m, &f, ErrorCode::TooLarge);
        // Başlık yok ya da yalan: akış sınırda kesilir.
        let big = vec![0x42u8; MAX_COMPRESSED as usize + 10];
        let mut f = FakeFetch::new(big);
        f.length = None;
        assert_rejected(&m, &f, ErrorCode::TooLarge);
        let mut f = FakeFetch::new(vec![0x42u8; MAX_COMPRESSED as usize + 10]);
        f.length = Some(100);
        assert_rejected(&m, &f, ErrorCode::TooLarge);
    }

    #[test]
    fn decompression_bomb_is_capped() {
        // 64 MiB sıfır birkaç KB'a sıkışır; açılırken 4 MiB'ta durulmalı.
        let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::best());
        let zeros = vec![0u8; 1024 * 1024];
        for _ in 0..64 {
            e.write_all(&zeros).unwrap();
        }
        let bomb = e.finish().unwrap();
        assert!(bomb.len() < 100_000, "{}", bomb.len());
        let so = fake_so(9);
        let m = manifest_for(&so, &bomb);
        assert_rejected(&m, &FakeFetch::new(bomb), ErrorCode::TooLarge);
    }

    #[test]
    fn broken_connection_and_read_timeout_are_reported() {
        let so = fake_so(10);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let mut f = FakeFetch::new(c.clone());
        f.fail_after = Some((5000, io::ErrorKind::ConnectionReset));
        assert_rejected(&m, &f, ErrorCode::Network);
        let mut f = FakeFetch::new(c);
        f.fail_after = Some((5000, io::ErrorKind::TimedOut));
        assert_rejected(&m, &f, ErrorCode::Timeout);
    }

    #[test]
    fn non_pinned_urls_are_refused_before_any_request() {
        let so = fake_so(11);
        let c = bz2(&so);
        for url in [
            "http://ciscobinary.openh264.org/libopenh264-9.9.9-linux64.8.so.bz2",
            "https://evil.example/libopenh264-9.9.9-linux64.8.so.bz2",
            "https://user:pw@ciscobinary.openh264.org/x.bz2",
            "https://ciscobinary.openh264.org@evil.example/x.bz2",
            "https://ciscobinary.openh264.org.evil.example/x.bz2",
            "https://ciscobinary.openh264.org:8443/x.bz2",
            "ftp://ciscobinary.openh264.org/x.bz2",
        ] {
            let mut m = manifest_for(&so, &c);
            m.url = url;
            let f = FakeFetch::new(c.clone());
            let t = tempfile::tempdir().unwrap();
            let dir = component_dir(t.path());
            assert_eq!(run(&dir, &m, &f), Err(ErrorCode::Network), "{url}");
            assert_eq!(f.calls.load(Ordering::Relaxed), 0, "{url}");
            assert!(names(t.path()).is_empty(), "{url}: dizin bile açılmamalı");
        }
    }

    #[test]
    fn cancel_while_downloading_leaves_nothing() {
        static CANCEL: AtomicBool = AtomicBool::new(false);
        let so = fake_so(12);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let mut f = FakeFetch::new(c);
        f.cancel_after = Some((4096, &CANCEL));
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        assert_eq!(
            install(&dir, &m, &f, &CANCEL, &mut |_| {}),
            Err(ErrorCode::Cancelled)
        );
        assert_eq!(names(&dir), [LOCK_FILE]);
    }

    #[test]
    fn cancel_after_verification_leaves_nothing() {
        let so = fake_so(13);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        let cancel = AtomicBool::new(false);
        // Doğrulama bitince (ilerleme ≥ 0,95) iptal: yazma başlamadan ya da yeniden adlandırmadan
        // önce durulmalı.
        let r = install(&dir, &m, &FakeFetch::new(c), &cancel, &mut |p| {
            if p >= 0.95 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert_eq!(r, Err(ErrorCode::Cancelled));
        assert_eq!(names(&dir), [LOCK_FILE]);
    }

    #[test]
    fn concurrent_install_is_busy() {
        let so = fake_so(14);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        fs::create_dir_all(&dir).unwrap();
        let held = InstallLock::try_acquire(&dir).unwrap();
        assert!(lock_held(&dir));
        assert_eq!(
            InstallLock::try_acquire(&dir).err(),
            Some(ErrorCode::Busy),
            "ikinci kilit"
        );
        let f = FakeFetch::new(c.clone());
        assert_eq!(run(&dir, &m, &f), Err(ErrorCode::Busy));
        assert_eq!(
            f.calls.load(Ordering::Relaxed),
            0,
            "kilit ağdan önce alınır"
        );
        assert_eq!(
            status(Some(t.path()), &m, false, false, None).state,
            State::Downloading,
            "başka örneğin indirmesi görünür"
        );
        drop(held);
        assert!(!lock_held(&dir));
        run(&dir, &m, &FakeFetch::new(c)).unwrap();
    }

    #[test]
    fn stale_temps_are_swept_but_nothing_else() {
        let (_t, dir, m, so) = installed(15);
        let ours = [
            ".pathfinder-component-999999-0.tmp",
            ".pathfinder-component-1-12.tmp",
        ];
        let others = [
            "notlar.txt",
            ".pathfinder-component-x.tmp",
            ".pathfinder-component-1-2.tmp.bak",
            ".pathfinder-123-0.tmp",
            "pathfinder-component-1-0.tmp",
        ];
        for n in ours.iter().chain(&others) {
            fs::write(dir.join(n), b"x").unwrap();
        }
        // Kendi adımızı taşıyan bir dizin ve sembolik bağ silinmez.
        fs::create_dir(dir.join(".pathfinder-component-5-5.tmp")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", dir.join(".pathfinder-component-6-6.tmp"))
            .unwrap();

        // Kilit tutuluyken (kurulum sürüyor) hiçbir şey silinmez.
        let held = InstallLock::try_acquire(&dir).unwrap();
        assert_eq!(sweep_stale(&dir), 0);
        for n in &ours {
            assert!(dir.join(n).exists());
        }
        drop(held);

        assert_eq!(sweep_stale(&dir), ours.len());
        for n in &ours {
            assert!(!dir.join(n).exists(), "{n}");
        }
        for n in &others {
            assert!(dir.join(n).exists(), "{n}");
        }
        assert!(dir.join(".pathfinder-component-5-5.tmp").is_dir());
        assert_eq!(fs::read(dir.join(m.file_name)).unwrap(), so);
        assert_eq!(inspect(&dir, &m), OnDisk::Installed(inspect_json(&dir)));
    }

    fn inspect_json(dir: &Path) -> Option<Installed> {
        serde_json::from_slice(&fs::read(dir.join(INSTALLED_JSON)).ok()?).ok()
    }

    #[test]
    fn temps_of_a_killed_child_are_removed() {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        fs::create_dir_all(&dir).unwrap();
        for n in [
            ".pathfinder-component-77-0.tmp",
            ".pathfinder-component-77-3.tmp",
            ".pathfinder-component-78-0.tmp",
            "baska.tmp",
        ] {
            fs::write(dir.join(n), b"x").unwrap();
        }
        remove_temps_of(&dir, 77);
        assert_eq!(names(&dir), [".pathfinder-component-78-0.tmp", "baska.tmp"]);
    }

    #[test]
    fn failed_update_keeps_the_old_good_install() {
        let (t, dir, m, so) = installed(16);
        let before = inspect_json(&dir).unwrap();
        // Aynı sürüm yeniden indiriliyor ama sunucu bozuk veri veriyor.
        let other = fake_so(99);
        let mut bad = FakeFetch::new(bz2(&other));
        bad.length = None;
        assert_eq!(run(&dir, &m, &bad), Err(ErrorCode::HashMismatch));
        assert_eq!(fs::read(dir.join(m.file_name)).unwrap(), so);
        assert_eq!(inspect_json(&dir), Some(before));
        assert!(temps(&dir).is_empty());
        assert_eq!(
            usable_path(t.path(), &enabled()).is_some(),
            m == OFFICIAL,
            "deneme manifesti resmi değil"
        );
        assert!(matches!(inspect(&dir, &m), OnDisk::Installed(_)));
    }

    #[test]
    fn unwritable_dir_is_a_write_error() {
        let so = fake_so(17);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        // Bileşenler dizininin yerinde bir dosya var.
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("components"), b"x").unwrap();
        let f = FakeFetch::new(c.clone());
        assert_eq!(run(&component_dir(t.path()), &m, &f), Err(ErrorCode::Write));
        assert_eq!(f.calls.load(Ordering::Relaxed), 0);

        // Salt okunur üst dizin.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let t = tempfile::tempdir().unwrap();
            let comps = t.path().join("components");
            fs::create_dir(&comps).unwrap();
            fs::set_permissions(&comps, fs::Permissions::from_mode(0o500)).unwrap();
            // root'ta izinler yazmayı engellemez; o zaman bu kısım anlamsız.
            if fs::write(comps.join("deneme"), b"x").is_err() {
                assert_eq!(
                    run(&component_dir(t.path()), &m, &FakeFetch::new(c.clone())),
                    Err(ErrorCode::Write)
                );
            }
            fs::set_permissions(&comps, fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(
            io_code(&io::Error::from(io::ErrorKind::StorageFull)),
            ErrorCode::DiskFull
        );
        assert_eq!(
            io_code(&io::Error::from(io::ErrorKind::QuotaExceeded)),
            ErrorCode::DiskFull
        );
        assert_eq!(
            io_code(&io::Error::from(io::ErrorKind::PermissionDenied)),
            ErrorCode::Write
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_component_dir_is_refused() {
        let so = fake_so(18);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let t = tempfile::tempdir().unwrap();
        let elsewhere = t.path().join("baska-yer");
        fs::create_dir(&elsewhere).unwrap();
        fs::create_dir(t.path().join("components")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, component_dir(t.path())).unwrap();
        assert_eq!(
            run(&component_dir(t.path()), &m, &FakeFetch::new(c)),
            Err(ErrorCode::UnsafePath)
        );
        assert!(names(&elsewhere).is_empty());
    }

    #[test]
    fn status_survives_restart_and_detects_breakage() {
        let (t, dir, m, _so) = installed(19);
        let s = status(Some(t.path()), &m, true, false, None);
        assert_eq!(s.state, State::Installed);
        assert!(s.enabled);
        assert_eq!(s.version.as_deref(), Some("9.9.9"));

        // Bir bayt değişti: bozuk; kendiliğinden yeniden indirilmez (Fetch yok).
        let p = dir.join(m.file_name);
        let mut b = fs::read(&p).unwrap();
        b[1000] ^= 0xff;
        fs::write(&p, &b).unwrap();
        assert_eq!(inspect(&dir, &m), OnDisk::Broken);
        let s = status(Some(t.path()), &m, true, false, Some(ErrorCode::Network));
        assert_eq!(s.state, State::Broken);
        assert_eq!(s.last_error, Some(ErrorCode::Network));

        // Kısaltılmış dosya.
        fs::write(&p, &b[..100]).unwrap();
        assert_eq!(inspect(&dir, &m), OnDisk::Broken);

        // Dosya silinmiş ama installed.json duruyor.
        fs::remove_file(&p).unwrap();
        assert_eq!(inspect(&dir, &m), OnDisk::Broken);

        // Süren indirme her şeyin önünde.
        assert_eq!(
            status(Some(t.path()), &m, true, true, None).state,
            State::Downloading
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_library_is_broken_not_followed() {
        let (t, dir, m, so) = installed(20);
        let real = t.path().join("gercek.so");
        fs::write(&real, &so).unwrap();
        let p = dir.join(m.file_name);
        fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink(&real, &p).unwrap();
        assert_eq!(inspect(&dir, &m), OnDisk::Broken);
    }

    #[test]
    fn json_without_library_and_library_without_json() {
        let (_t, dir, m, _so) = installed(21);
        // installed.json bozuk ya da yok: kurulu dosya sağlamsa kurulu sayılır (yalnızca bilgi).
        fs::write(dir.join(INSTALLED_JSON), b"{bozuk").unwrap();
        assert_eq!(inspect(&dir, &m), OnDisk::Installed(None));
        fs::remove_file(dir.join(INSTALLED_JSON)).unwrap();
        assert_eq!(inspect(&dir, &m), OnDisk::Installed(None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn usable_path_rules() {
        // Deneme manifestiyle `usable_path` (resmi manifest) hiçbir zaman bir yol dönmemeli:
        // resmi dosya adıyla sahte baytlar bozuk sayılır.
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(OFFICIAL.file_name), fake_so(22)).unwrap();
        assert_eq!(usable_path(t.path(), &enabled()), None);
        assert_eq!(usable_path(t.path(), &Settings::default()), None);

        // Kurallar `usable_path_with` üzerinden deneme manifestiyle.
        let (t, dir, m, _so) = installed(23);
        let off = Settings::default();
        assert_eq!(usable_path_with(t.path(), &off, &m), None, "kapalı");
        assert_eq!(
            usable_path_with(t.path(), &enabled(), &m),
            Some(dir.join(m.file_name))
        );
        // Bozulunca kullanılmaz.
        let p = dir.join(m.file_name);
        let mut b = fs::read(&p).unwrap();
        b[0] ^= 1;
        fs::write(&p, &b).unwrap();
        assert_eq!(usable_path_with(t.path(), &enabled(), &m), None, "bozuk");
        fs::remove_file(&p).unwrap();
        assert_eq!(usable_path_with(t.path(), &enabled(), &m), None, "yok");
    }

    #[test]
    fn remove_deletes_only_our_files_and_respects_users() {
        let (t, dir, m, _so) = installed(24);
        fs::write(dir.join("kullanicinin-dosyasi.txt"), b"x").unwrap();
        fs::write(dir.join(".pathfinder-component-4-4.tmp"), b"x").unwrap();
        let uses = Arc::new(UseCounter::default());

        let g = uses.acquire();
        assert_eq!(uses.count(), 1);
        assert_eq!(remove(&dir, &m, &uses), Err(ErrorCode::InUse));
        assert!(dir.join(m.file_name).exists());
        drop(g);
        assert_eq!(uses.count(), 0);

        let held = InstallLock::try_acquire(&dir).unwrap();
        assert_eq!(remove(&dir, &m, &uses), Err(ErrorCode::Busy));
        assert!(dir.join(m.file_name).exists());
        drop(held);

        remove(&dir, &m, &uses).unwrap();
        assert_eq!(names(&dir), [LOCK_FILE, "kullanicinin-dosyasi.txt"]);
        assert_eq!(inspect(&dir, &m), OnDisk::NotInstalled);
        assert_eq!(
            status(Some(t.path()), &m, false, false, None).state,
            State::NotInstalled
        );
        // İkinci kez kaldırmak ve hiç kurulmamış bileşeni kaldırmak sorun değil.
        remove(&dir, &m, &uses).unwrap();
        let empty = tempfile::tempdir().unwrap();
        remove(&component_dir(empty.path()), &m, &uses).unwrap();
        assert!(names(empty.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn remove_refuses_symlinks() {
        // Kurulu dosyanın yerinde sembolik bağ: hedef silinmez, hiçbir şey silinmez.
        let (t, dir, m, so) = installed(25);
        let target = t.path().join("hedef.so");
        fs::write(&target, &so).unwrap();
        let p = dir.join(m.file_name);
        fs::remove_file(&p).unwrap();
        std::os::unix::fs::symlink(&target, &p).unwrap();
        let uses = UseCounter::default();
        assert_eq!(remove(&dir, &m, &uses), Err(ErrorCode::UnsafePath));
        assert!(target.exists());
        assert!(dir.join(INSTALLED_JSON).exists(), "hiçbir şey silinmemeli");

        // Bileşen dizininin kendisi sembolik bağ.
        let t2 = tempfile::tempdir().unwrap();
        let elsewhere = t2.path().join("baska");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join(m.file_name), b"x").unwrap();
        fs::create_dir(t2.path().join("components")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, component_dir(t2.path())).unwrap();
        assert_eq!(
            remove(&component_dir(t2.path()), &m, &uses),
            Err(ErrorCode::UnsafePath)
        );
        assert!(elsewhere.join(m.file_name).exists());
    }

    #[test]
    fn error_codes_are_camel_case() {
        for (c, s) in [
            (ErrorCode::HashMismatch, "hashMismatch"),
            (ErrorCode::TooLarge, "tooLarge"),
            (ErrorCode::DiskFull, "diskFull"),
            (ErrorCode::InUse, "inUse"),
        ] {
            assert_eq!(c.as_str(), s);
            assert_eq!(serde_json::to_value(c).unwrap(), s);
        }
        let s = status(None, &OFFICIAL, false, false, Some(ErrorCode::Tls));
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({
                "state": "notInstalled",
                "enabled": false,
                "version": null,
                "availableVersion": "2.7.0",
                "lastError": "tls"
            })
        );
    }
}
