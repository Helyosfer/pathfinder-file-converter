//! Bu bilgisayarda tutulan iki küçük dosya, ikisi de `~/.local/share/pathfinder` içinde ve
//! hiçbir yere gönderilmez:
//! - `usage.json`: hangi dönüşümün ne sıklıkla seçildiği. Dosyada dosya adı ya da yol yoktur,
//!   yalnızca "png>jpg" gibi biçim çiftleri vardır.
//! - `settings.json`: ayarlar ve profiller (`settings` modülü).

mod settings;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub use settings::{HwVideo, Perf, PerfLevel, Profile, Settings};

use pf_core::Format;
use serde::{Deserialize, Serialize};

/// Bir kullanımın etkisi bu kadar günde yarıya iner: eski alışkanlıklar yavaşça silinir.
const HALF_LIFE_DAYS: f64 = 30.0;
const FILE_NAME: &str = "usage.json";
const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Data {
    version: u32,
    routes: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Entry {
    score: f64,
    /// Puanın hesaplandığı an (Unix saniyesi).
    at: u64,
}

#[derive(Debug, Clone)]
pub struct Usage {
    file: Option<PathBuf>,
    data: Data,
}

impl Usage {
    /// Veri dizinindeki dosyayı okur. Dosya yoksa ya da okunamıyorsa boş başlar; bozuk dosya
    /// bir sonraki kayıtta yenisiyle değiştirilir (kaybedilen yalnızca sıralama tercihleridir).
    pub fn load(dir: &Path) -> Self {
        let file = dir.join(FILE_NAME);
        let data = fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Data>(&b).ok())
            .filter(|d| d.version == VERSION)
            .unwrap_or_default();
        Usage {
            file: Some(file),
            data,
        }
    }

    /// Diske yazmayan, yalnızca bellekte tutulan sayaç (veri dizini bulunamadığında).
    pub fn in_memory() -> Self {
        Usage {
            file: None,
            data: Data::default(),
        }
    }

    /// `now` anındaki sönümlenmiş kullanım puanı.
    pub fn score(&self, from: Format, to: Format, now: u64) -> f64 {
        self.data
            .routes
            .get(&key(from, to))
            .map_or(0.0, |e| decay(e.score, e.at, now))
    }

    /// Bir dönüşümü kaydeder ve dosyaya yazar. Yazma başarısız olsa da bellekteki sayı güncel
    /// kalır.
    pub fn record(&mut self, from: Format, to: Format, now: u64) -> io::Result<()> {
        let score = self.score(from, to, now) + 1.0;
        self.data.version = VERSION;
        self.data
            .routes
            .insert(key(from, to), Entry { score, at: now });
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let dir = file.parent().expect("veri dosyasının dizini var");
        let bytes = serde_json::to_vec_pretty(&self.data).map_err(io::Error::other)?;
        write_atomic(dir, FILE_NAME, &bytes)
    }
}

/// `dir/name` dosyasını önce gizli bir geçici dosyaya yazıp sonra yeniden adlandırarak
/// değiştirir: okuyan ya eski ya yeni dosyanın tamamını görür, yarım dosya kalmaz.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    create_private_dir(dir)?;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{name}.{}-{n}.tmp", std::process::id()));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, dir.join(name))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn key(from: Format, to: Format) -> String {
    format!("{}>{}", from.ext(), to.ext())
}

fn decay(score: f64, at: u64, now: u64) -> f64 {
    let days = now.saturating_sub(at) as f64 / 86_400.0;
    score * 0.5_f64.powf(days / HALF_LIFE_DAYS)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    match fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
    {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Uygulamanın veri dizini: `$XDG_DATA_HOME/pathfinder` ya da `~/.local/share/pathfinder`.
/// Hata ayıklama derlemesinde `PF_DATA_DIR` bunun yerine geçer (testler ve denemeler gerçek
/// veriye dokunmasın diye); yayın derlemesinde bu değişken yok sayılır.
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("PF_DATA_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())?;
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(base.join("pathfinder"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Format::*;

    const DAY: u64 = 86_400;

    #[test]
    fn record_persists_and_reloads() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("pf");
        let mut u = Usage::load(&dir);
        assert_eq!(u.score(Png, Jpeg, 0), 0.0);
        u.record(Png, Jpeg, 1000).unwrap();
        u.record(Png, Jpeg, 1000).unwrap();
        let again = Usage::load(&dir);
        assert!((again.score(Png, Jpeg, 1000) - 2.0).abs() < 1e-9);
        assert_eq!(again.score(Jpeg, Png, 1000), 0.0);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["usage.json"]);
    }

    #[test]
    fn scores_halve_every_thirty_days() {
        let mut u = Usage::in_memory();
        u.record(Png, Webp, 0).unwrap();
        assert!((u.score(Png, Webp, 30 * DAY) - 0.5).abs() < 1e-9);
        assert!((u.score(Png, Webp, 60 * DAY) - 0.25).abs() < 1e-9);
        // Yeni kayıt eskisinin sönümlenmiş değerine eklenir.
        u.record(Png, Webp, 30 * DAY).unwrap();
        assert!((u.score(Png, Webp, 30 * DAY) - 1.5).abs() < 1e-9);
    }

    #[test]
    fn clock_going_backwards_does_not_inflate() {
        let mut u = Usage::in_memory();
        u.record(Png, Webp, 100 * DAY).unwrap();
        assert!((u.score(Png, Webp, 0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn corrupt_file_starts_empty_and_is_replaced() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(FILE_NAME), b"{bozuk").unwrap();
        let mut u = Usage::load(d.path());
        assert_eq!(u.score(Png, Jpeg, 0), 0.0);
        u.record(Png, Jpeg, 0).unwrap();
        assert!(Usage::load(d.path()).score(Png, Jpeg, 0) > 0.0);
    }

    #[test]
    fn file_holds_only_format_pairs() {
        let d = tempfile::tempdir().unwrap();
        let mut u = Usage::load(d.path());
        u.record(Svg, Pdf, 5).unwrap();
        let text = fs::read_to_string(d.path().join(FILE_NAME)).unwrap();
        assert!(text.contains("\"svg>pdf\""), "{text}");
    }
}
