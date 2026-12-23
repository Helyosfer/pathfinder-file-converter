//! İsteğe bağlı H.264 bileşeni: Cisco'nun resmi OpenH264 ikilisi
//! (`docs/OPENH264-ARCHITECTURE.md` §3.2, §3.4).
//!
//! Paketlenen `pf-ffmpeg` OpenH264 kodu içermez. Onun `libopenh264` kodlayıcısı küçük bir ara
//! katmana bağlıdır; ara katman gerçek kütüphaneyi yalnızca `PF_OPENH264_FD` ortam
//! değişkenindeki dosya tanıtıcısından (`/proc/self/fd/N`) yükler. Bu modül o tanıtıcıyı
//! hazırlar:
//!
//! 1. Kurulu dosya açılır: sembolik bağ ve normal olmayan dosya (dizin, boru, aygıt) reddedilir.
//! 2. En çok `SO_SIZE + 1` bayt okunur ve mühürlenebilir bir memfd'ye kopyalanır.
//! 3. memfd mühürlenir (yazma, büyütme, küçültme ve yeni mühür kapalı).
//! 4. Boyut ve SHA-256, kaynaktan okunan arabellek üzerinde değil, **memfd'nin kendisinden geri
//!    okunarak** denetlenir. Böylece denetimle yükleme arasında içerik değiştirilemez; dönüşüm
//!    sürerken kurulu dosya silinse ya da değişse bile çalışan iş etkilenmez.
//!
//! memfd `MFD_CLOEXEC` ile açılır: varsayılanda hiçbir alt sürece geçmez. Yalnızca libopenh264
//! kullanan ffmpeg çağrısında, alt süreçte `FD_CLOEXEC` kaldırılır (`video/ffmpeg.rs`).

use std::path::Path;

use crate::ConvertError;

/// Manifest: kodda sabit, iki ayrı kanaldan doğrulanmış resmi Linux x86_64 ikilisi.
pub const VERSION: &str = "2.7.0";
/// Kurulu dosyanın adı (Cisco'nun dağıttığı ad, `.bz2` açılmış hâli).
pub const SO_FILE: &str = "libopenh264-2.7.0-linux64.8.so";
/// Açılmış `.so` dosyasının bayt cinsinden boyutu.
pub const SO_SIZE: u64 = 1_701_040;
/// Açılmış `.so` dosyasının SHA-256'sı (küçük harf onaltılık; Cisco'nun hash dosyasıyla aynı).
pub const SO_SHA256: &str = "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3";
/// Kütüphanenin SONAME'i.
pub const SONAME: &str = "libopenh264.so.8";
/// Lisansın istediği zorunlu metin (arayüzde bileşenin yanında gösterilir).
pub const ATTRIBUTION: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";

/// Doğrulanmış, mühürlü bellek kopyası. Kurulu dosyanın yolunu tutmaz.
pub struct H264Codec {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
}

impl std::fmt::Debug for H264Codec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Yol ya da içerik yazılmaz; yalnızca sürüm.
        f.debug_struct("H264Codec")
            .field("version", &VERSION)
            .finish_non_exhaustive()
    }
}

#[cfg(target_os = "linux")]
impl std::os::fd::AsFd for H264Codec {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl H264Codec {
    /// Kurulu bileşeni doğrulayıp mühürlü memfd'ye yükler. Dosya yoksa, normal dosya değilse,
    /// sembolik bağsa ya da boyutu veya SHA-256'sı manifestle uyuşmuyorsa `H264Broken`.
    #[cfg(target_os = "linux")]
    pub fn load(path: &Path) -> Result<H264Codec, ConvertError> {
        let bytes = linux::read_regular(path).ok_or(ConvertError::H264Broken)?;
        if bytes.len() as u64 != SO_SIZE {
            return Err(ConvertError::H264Broken);
        }
        let fd = linux::sealed_memfd(&bytes).ok_or(ConvertError::H264Broken)?;
        drop(bytes);
        // Denetim memfd'nin içeriği üzerinde: yükleyecek olan ffmpeg tam olarak bunu görür.
        let (len, digest) = linux::hash_fd(&fd).ok_or(ConvertError::H264Broken)?;
        if len != SO_SIZE || digest != SO_SHA256 {
            return Err(ConvertError::H264Broken);
        }
        Ok(H264Codec { fd })
    }

    /// Windows (`LoadLibraryW`, doğrulanmış mutlak yol, Authenticode) ileride eklenecek; o zamana
    /// dek başka sistemlerde bileşen kullanılamaz.
    #[cfg(not(target_os = "linux"))]
    pub fn load(_path: &Path) -> Result<H264Codec, ConvertError> {
        Err(ConvertError::MissingComponent)
    }

    /// Yalnızca birim testleri: manifest denetimi olmadan mühürlü memfd (dosya tanıtıcısının
    /// hangi alt sürece geçtiğini sınamak için).
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn for_test(bytes: &[u8]) -> H264Codec {
        H264Codec {
            fd: linux::sealed_memfd(bytes).expect("memfd"),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::fs::{FileExt, OpenOptionsExt};
    use std::path::Path;

    use sha2::{Digest, Sha256};

    use super::SO_SIZE;

    /// Yalnızca normal dosya, en çok `SO_SIZE + 1` bayt. Sembolik bağ (`O_NOFOLLOW`) ve boru
    /// (`O_NONBLOCK`: açarken beklemez; sonra türünden reddedilir) kabul edilmez.
    pub(super) fn read_regular(path: &Path) -> Option<Vec<u8>> {
        if !std::fs::symlink_metadata(path).ok()?.file_type().is_file() {
            return None;
        }
        let f = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(path)
            .ok()?;
        // Açılan şeyin kendisi de normal dosya olmalı (denetimle açma arasında değişmişse).
        if !f.metadata().ok()?.file_type().is_file() {
            return None;
        }
        let mut buf = Vec::with_capacity(SO_SIZE as usize + 1);
        f.take(SO_SIZE + 1).read_to_end(&mut buf).ok()?;
        Some(buf)
    }

    /// Baytları mühürlenebilir memfd'ye yazar ve mühürler: yazma, büyütme, küçültme ve yeni
    /// mühür (dolayısıyla mühür kaldırma) kapalı.
    pub(super) fn sealed_memfd(bytes: &[u8]) -> Option<OwnedFd> {
        // SAFETY: Sabit, NUL ile biten ad ve geçerli bayraklar; dönen tanıtıcı hemen sahiplenilir.
        let raw = unsafe {
            libc::memfd_create(
                c"pf-openh264".as_ptr(),
                libc::MFD_ALLOW_SEALING | libc::MFD_CLOEXEC,
            )
        };
        if raw < 0 {
            return None;
        }
        // SAFETY: `raw` az önce açılan, başka kimsenin sahiplenmediği geçerli bir tanıtıcı.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut f = File::from(fd);
        f.write_all(bytes).ok()?;
        let fd = OwnedFd::from(f);
        let seals =
            libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL;
        // SAFETY: Geçerli tanıtıcıda yalnızca tamsayı argümanlı fcntl çağrıları.
        unsafe {
            if libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, seals) != 0 {
                return None;
            }
            if libc::fcntl(fd.as_raw_fd(), libc::F_GET_SEALS) & seals != seals {
                return None;
            }
        }
        Some(fd)
    }

    /// memfd'nin içeriğini baştan sona (konumdan bağımsız) okuyup boyut ve SHA-256 döner.
    pub(super) fn hash_fd(fd: &OwnedFd) -> Option<(u64, String)> {
        let f = File::from(fd.try_clone().ok()?);
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut off = 0u64;
        loop {
            let n = f.read_at(&mut buf, off).ok()?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            off += n as u64;
            if off > SO_SIZE {
                return None;
            }
        }
        let hex = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Some((off, hex))
    }
}
