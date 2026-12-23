//! İsteğe bağlı OpenH264 bileşeninin yüklenmesi (`pf_convert::openh264`): yalnızca manifestteki
//! boyut ve SHA-256'yla birebir aynı, normal dosya olan Cisco ikilisi kabul edilir; içerik
//! mühürlü bir memfd'ye kopyalanır ve denetim o kopyanın üzerinde yapılır.
//!
//! Cisco'nun ikilisi depoda yoktur. Gerçek dosyayla yapılan sınamalar onu `PF_TEST_OPENH264`
//! ortam değişkeninden okur; ayarlı değilse standart hataya "ATLANDI" yazıp döner.

#![cfg(target_os = "linux")]

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::path::PathBuf;

use pf_convert::openh264::{self, H264Codec};
use pf_convert::ConvertError;

/// Atlanan sınamayı standart hataya yazar ve `PF_SKIP_LEDGER` dizini verilmişse deftere kaydeder
/// (`scripts/test-skips.py` test adı sayarak özetler). Doğrudan yazılır (`eprintln!` değil): libtest başarılı
/// sınamaların `eprintln!` çıktısını yutar, atlama sessiz kalırdı. `tam`: testin gövdesi hiç çalışmadı;
/// `kismi`: test çalıştı ama adı geçen alt beklenti çalışmadı. Değişken verilmezse `PF_TEST_OPENH264`.
macro_rules! atlandi {
    (tam, $($t:tt)*) => { atlandi!(@ "PF_TEST_OPENH264", "tam", $($t)*) };
    (kismi, $($t:tt)*) => { atlandi!(@ "PF_TEST_OPENH264", "kismi", $($t)*) };
    (@ $var:expr, $kind:expr, $($t:tt)*) => {{
        use std::io::Write as _;
        let what = format!($($t)*);
        let test = std::thread::current()
            .name()
            .unwrap_or("?")
            .rsplit("::")
            .next()
            .unwrap_or("?")
            .to_string();
        let kind = if $kind == "tam" { "tam" } else { "kısmi" };
        let _ = writeln!(
            std::io::stderr(),
            "ATLANDI ({} yok, {kind}): {test}: {what}",
            $var
        );
        if let Some(dir) = std::env::var_os("PF_SKIP_LEDGER").filter(|d| !d.is_empty()) {
            let file = std::path::Path::new(&dir).join(format!("{}.tsv", std::process::id()));
            // Tek yazma çağrısı (O_APPEND): aynı süreçteki paralel testlerin satırları karışmaz.
            let line = format!("{}\t{}\t{test}\t{what}\n", $var, $kind);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }};
}

/// Sınama için Cisco ikilisinin yolu (yoksa `None`, atlandığı yazılır).
fn real(test: &str) -> Option<PathBuf> {
    match std::env::var_os("PF_TEST_OPENH264").filter(|p| !p.is_empty()) {
        Some(p) => Some(PathBuf::from(p)),
        None => {
            atlandi!(tam, "{test}");
            None
        }
    }
}

/// Basit, tohumlu sözde rastgele baytlar.
fn noise(len: usize) -> Vec<u8> {
    let mut s = 0x9e37_79b9_u32;
    (0..len)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as u8
        })
        .collect()
}

#[test]
fn manifest_matches_the_official_cisco_binary() {
    assert_eq!(openh264::VERSION, "2.7.0");
    assert_eq!(openh264::SO_FILE, "libopenh264-2.7.0-linux64.8.so");
    assert_eq!(openh264::SO_SIZE, 1_701_040);
    assert_eq!(
        openh264::SO_SHA256,
        "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3"
    );
    assert_eq!(openh264::SONAME, "libopenh264.so.8");
    assert_eq!(
        openh264::ATTRIBUTION,
        "OpenH264 Video Codec provided by Cisco Systems, Inc."
    );
}

#[test]
fn rejects_missing_directory_and_wrong_files() {
    let d = tempfile::tempdir().unwrap();
    // Yok.
    assert_eq!(
        H264Codec::load(&d.path().join("yok.so")).unwrap_err(),
        ConvertError::H264Broken
    );
    // Dizin.
    assert_eq!(
        H264Codec::load(d.path()).unwrap_err(),
        ConvertError::H264Broken
    );
    // Boş dosya.
    let empty = d.path().join("bos.so");
    fs::write(&empty, b"").unwrap();
    assert_eq!(
        H264Codec::load(&empty).unwrap_err(),
        ConvertError::H264Broken
    );
    // Başka bir ELF (/bin/true kopyası): boyut da özet de tutmaz.
    let other = d.path().join("true.so");
    fs::copy("/bin/true", &other).unwrap();
    assert_eq!(
        H264Codec::load(&other).unwrap_err(),
        ConvertError::H264Broken
    );
    // Boyutu doğru ama içeriği yanlış: yalnızca SHA-256 yakalar.
    let same_size = d.path().join("ayni-boyut.so");
    fs::write(&same_size, noise(openh264::SO_SIZE as usize)).unwrap();
    assert_eq!(
        H264Codec::load(&same_size).unwrap_err(),
        ConvertError::H264Broken
    );
    // Bir bayt uzun: okuma SO_SIZE + 1'de durur, reddedilir.
    let long = d.path().join("uzun.so");
    fs::write(&long, noise(openh264::SO_SIZE as usize + 1)).unwrap();
    assert_eq!(
        H264Codec::load(&long).unwrap_err(),
        ConvertError::H264Broken
    );
    // Çok büyük dosya da (okuma sınırlı) reddedilir.
    let huge = d.path().join("buyuk.so");
    fs::write(&huge, noise(4 * openh264::SO_SIZE as usize)).unwrap();
    assert_eq!(
        H264Codec::load(&huge).unwrap_err(),
        ConvertError::H264Broken
    );
    assert_eq!(ConvertError::H264Broken.code(), "h264Broken");
}

#[test]
fn rejects_symlinks_and_fifos() {
    let d = tempfile::tempdir().unwrap();
    // Bağın hedefi gerçek ikili olsa bile bağ reddedilir.
    let target = match std::env::var_os("PF_TEST_OPENH264").filter(|p| !p.is_empty()) {
        Some(p) => {
            let t = d.path().join(openh264::SO_FILE);
            fs::copy(p, &t).unwrap();
            assert!(H264Codec::load(&t).is_ok(), "kopyası yüklenebilmeli");
            t
        }
        None => {
            atlandi!(kismi, "sembolik bağın hedefi gerçek Cisco ikilisiyken ret");
            let t = d.path().join("hedef.so");
            fs::write(&t, noise(1000)).unwrap();
            t
        }
    };
    let link = d.path().join("bag.so");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert_eq!(
        H264Codec::load(&link).unwrap_err(),
        ConvertError::H264Broken
    );
    // Adlandırılmış boru: açarken beklemeden reddedilir.
    let fifo = d.path().join("boru.so");
    let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    assert_eq!(
        H264Codec::load(&fifo).unwrap_err(),
        ConvertError::H264Broken
    );
}

#[test]
fn accepts_the_real_binary_into_a_sealed_memfd() {
    let Some(path) = real("gerçek Cisco ikilisinin yüklenmesi ve mühürlü memfd") else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let copy = d.path().join(openh264::SO_FILE);
    fs::copy(&path, &copy).unwrap();
    let codec = H264Codec::load(&copy).expect("PF_TEST_OPENH264 yüklenemedi");
    let original = fs::read(&path).unwrap();

    // Yüklendikten sonra dosya değişse ya da silinse bile memfd'deki kopya aynı kalır.
    fs::write(&copy, noise(16)).unwrap();
    fs::remove_file(&copy).unwrap();

    let mut mem = fs::File::from(codec.as_fd().try_clone_to_owned().unwrap());
    let mut back = Vec::new();
    mem.seek(SeekFrom::Start(0)).unwrap();
    mem.read_to_end(&mut back).unwrap();
    assert_eq!(back.len() as u64, openh264::SO_SIZE);
    assert!(back == original, "memfd içeriği kaynakla aynı olmalı");

    // Mühürler: yazma, büyütme, küçültme ve yeni mühür kaldırma hepsi kapalı.
    let fd = mem.as_raw_fd();
    let seals = unsafe { libc::fcntl(fd, libc::F_GET_SEALS) };
    let want = libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE;
    assert_eq!(seals & want, want, "mühürler: {seals:#x}");
    mem.seek(SeekFrom::Start(0)).unwrap();
    assert!(
        mem.write_all(b"\x7fXLF").is_err(),
        "mühürlü memfd'ye yazılabildi"
    );
    assert!(mem.set_len(10).is_err(), "mühürlü memfd küçültülebildi");
    assert!(
        mem.set_len(openh264::SO_SIZE + 1).is_err(),
        "mühürlü memfd büyütülebildi"
    );
    assert_eq!(
        unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, 0) },
        -1,
        "mühür kilidi (F_SEAL_SEAL) yok"
    );
    // Yazma hakkıyla yeniden açmak da (/proc/self/fd üzerinden) içeriği değiştiremez.
    let reopened = fs::OpenOptions::new()
        .write(true)
        .open(format!("/proc/self/fd/{fd}"));
    if let Ok(mut f) = reopened {
        assert!(f.write_all(b"x").is_err());
    }
    // Dosya tanıtıcısı çocuk süreçlere varsayılanda geçmez (FD_CLOEXEC).
    let flags = unsafe { libc::fcntl(codec.as_fd().as_raw_fd(), libc::F_GETFD) };
    assert_ne!(flags & libc::FD_CLOEXEC, 0);
    // Hata ayıklama çıktısı yol ya da içerik taşımaz.
    let dbg = format!("{codec:?}");
    assert!(dbg.contains("2.7.0") && !dbg.contains('/'), "{dbg}");
}
