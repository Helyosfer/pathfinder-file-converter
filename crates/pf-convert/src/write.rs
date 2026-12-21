//! Sonucu diske yazma. Önce aynı klasörde gizli bir geçici dosyaya yazılır, sonra boş bir ada
//! bağlanır. Var olan hiçbir dosyanın üzerine yazılmaz, yarım iş arkasında dosya bırakmaz.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pf_core::{output_name, page_name, pages_dir_name, Format};

use crate::ConvertError;

/// Aynı ad için denenecek en büyük sıra numarası (`foto (9999).jpg`).
const MAX_SUFFIX: u32 = 9999;

pub(crate) fn commit_file(
    dir: &Path,
    stem: &OsStr,
    to: Format,
    bytes: &[u8],
) -> Result<PathBuf, ConvertError> {
    let tmp = TempFile::create(dir)?;
    tmp.write(bytes)?;
    place_free(&tmp.path, dir, stem, to)
}

/// Geçici dosyayı ilk boş çıktı adına bağlar.
fn place_free(tmp: &Path, dir: &Path, stem: &OsStr, to: Format) -> Result<PathBuf, ConvertError> {
    for n in 0..=MAX_SUFFIX {
        let target = dir.join(output_name(stem, to, n));
        match place(tmp, &target) {
            Ok(()) => return Ok(target),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(ConvertError::from_write(&e)),
        }
    }
    Err(ConvertError::Write)
}

/// Belleğe sığmayabilecek çıktılar (uzun ses kayıtları) için akış hâlinde yazılan dosya.
/// Geçici dosyaya yazılır; `commit` ile boş bir ada bağlanır. `commit` çağrılmadan bırakılırsa
/// geçici dosya silinir.
pub(crate) struct StreamFile {
    file: io::BufWriter<File>,
    tmp: TempFile,
}

impl StreamFile {
    pub(crate) fn create(dir: &Path) -> Result<Self, ConvertError> {
        let tmp = TempFile::create(dir)?;
        let file = OpenOptions::new()
            .write(true)
            .open(&tmp.path)
            .map_err(|e| ConvertError::from_write(&e))?;
        Ok(StreamFile {
            file: io::BufWriter::with_capacity(1 << 20, file),
            tmp,
        })
    }

    pub(crate) fn commit(
        self,
        dir: &Path,
        stem: &OsStr,
        to: Format,
    ) -> Result<PathBuf, ConvertError> {
        let StreamFile { file, tmp } = self;
        let file = file
            .into_inner()
            .map_err(|e| ConvertError::from_write(e.error()))?;
        file.sync_all().map_err(|e| ConvertError::from_write(&e))?;
        drop(file);
        place_free(&tmp.path, dir, stem, to)
    }
}

impl Write for StreamFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl io::Seek for StreamFile {
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

/// Geçici dosyayı `target` adına taşır; `target` varsa `AlreadyExists` döner.
///
/// Sabit bağlantı (hard link) var olan bir adın üzerine asla yazmaz. Bağlantıyı desteklemeyen
/// dosya sistemlerinde (FAT/exFAT bellekler gibi) ad önce denetlenip yeniden adlandırılır.
fn place(tmp: &Path, target: &Path) -> io::Result<()> {
    match fs::hard_link(tmp, target) {
        Ok(()) => {
            let _ = fs::remove_file(tmp);
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            if fs::symlink_metadata(target).is_ok() {
                return Err(io::ErrorKind::AlreadyExists.into());
            }
            fs::rename(tmp, target)
        }
    }
}

/// Geçici dosya. Başka bir programın (ffmpeg) yolunu bilip içine yazdığı çıktılar için de
/// kullanılır: `commit` ile boş bir ada bağlanır, bırakılırsa silinir.
pub(crate) struct TempFile {
    path: PathBuf,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl TempFile {
    pub(crate) fn create(dir: &Path) -> Result<Self, ConvertError> {
        loop {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!(".pathfinder-{}-{n}.tmp", std::process::id()));
            // Çökme ya da elektrik kesintisinden sonra temizlenebilsin diye önce deftere yazılır.
            crate::journal::intent(&path);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {
                    crate::journal::created(&path);
                    return Ok(TempFile { path });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    // Bu ad bizim değil: niyet kaydı geri alınır, temizleyici ona dokunmaz.
                    crate::journal::not_ours(&path);
                    continue;
                }
                Err(e) => {
                    crate::journal::not_ours(&path);
                    return Err(ConvertError::from_write(&e));
                }
            }
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Dosyayı ilk boş çıktı adına bağlar.
    pub(crate) fn commit(
        self,
        dir: &Path,
        stem: &OsStr,
        to: Format,
    ) -> Result<PathBuf, ConvertError> {
        place_free(&self.path, dir, stem, to)
    }

    fn write(&self, bytes: &[u8]) -> Result<(), ConvertError> {
        let mut f = OpenOptions::new()
            .write(true)
            .open(&self.path)
            .map_err(|e| ConvertError::from_write(&e))?;
        f.write_all(bytes)
            .and_then(|()| f.sync_all())
            .map_err(|e| ConvertError::from_write(&e))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // Başarılı bağlamadan sonra zaten silinmiştir; hata yolunda burada temizlenir.
        let _ = fs::remove_file(&self.path);
    }
}

/// Çok sayfalı çıktı klasörü. Klasör bu iş için yeni açılır; iş tamamlanmadan bırakılırsa
/// içindekilerle birlikte silinir.
pub(crate) struct PagesDir {
    path: PathBuf,
    stem: std::ffi::OsString,
    total: usize,
    to: Format,
    files: Vec<PathBuf>,
    done: bool,
}

impl PagesDir {
    pub(crate) fn create(
        dir: &Path,
        stem: &OsStr,
        total: usize,
        to: Format,
    ) -> Result<Self, ConvertError> {
        for n in 0..=MAX_SUFFIX {
            let path = dir.join(pages_dir_name(stem, n));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(PagesDir {
                        path,
                        stem: stem.to_os_string(),
                        total,
                        to,
                        files: Vec::with_capacity(total),
                        done: false,
                    })
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(ConvertError::from_write(&e)),
            }
        }
        Err(ConvertError::Write)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// `page` 1'den başlar.
    pub(crate) fn add(&mut self, page: usize, bytes: &[u8]) -> Result<(), ConvertError> {
        let path = self
            .path
            .join(page_name(&self.stem, page, self.total, self.to));
        let mut f = File::options()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| ConvertError::from_write(&e))?;
        f.write_all(bytes)
            .and_then(|()| f.sync_all())
            .map_err(|e| ConvertError::from_write(&e))?;
        self.files.push(path);
        Ok(())
    }

    pub(crate) fn finish(mut self) -> (PathBuf, Vec<PathBuf>) {
        self.done = true;
        (
            std::mem::take(&mut self.path),
            std::mem::take(&mut self.files),
        )
    }
}

impl Drop for PagesDir {
    fn drop(&mut self) {
        if !self.done {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn writes_free_name_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("foto.jpg"), b"eski").unwrap();
        fs::write(d.path().join("foto (1).jpg"), b"eski").unwrap();
        let p = commit_file(d.path(), OsStr::new("foto"), Format::Jpeg, b"yeni").unwrap();
        assert_eq!(p, d.path().join("foto (2).jpg"));
        assert_eq!(fs::read(d.path().join("foto.jpg")).unwrap(), b"eski");
        assert_eq!(fs::read(&p).unwrap(), b"yeni");
        assert_eq!(
            names(d.path()),
            ["foto (1).jpg", "foto (2).jpg", "foto.jpg"]
        );
    }

    #[test]
    fn dangling_symlink_counts_as_taken() {
        let d = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/yok/hedef", d.path().join("a.png")).unwrap();
        let p = commit_file(d.path(), OsStr::new("a"), Format::Png, b"x").unwrap();
        assert_eq!(p, d.path().join("a (1).png"));
    }

    #[test]
    fn read_only_dir_reports_and_leaves_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        fs::set_permissions(d.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let r = commit_file(d.path(), OsStr::new("a"), Format::Png, b"x");
        fs::set_permissions(d.path(), fs::Permissions::from_mode(0o755)).unwrap();
        // root olarak izin denetimi yoktur.
        if r.is_err() {
            assert_eq!(r, Err(ConvertError::ReadOnly));
            assert!(names(d.path()).is_empty());
        }
    }

    #[test]
    fn pages_dir_numbering_and_cleanup() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("rapor")).unwrap();
        {
            let mut pages =
                PagesDir::create(d.path(), OsStr::new("rapor"), 3, Format::Png).unwrap();
            pages.add(1, b"1").unwrap();
            // finish çağrılmadan bırakılır: klasör silinmeli.
        }
        assert_eq!(names(d.path()), ["rapor"]);

        let mut pages = PagesDir::create(d.path(), OsStr::new("rapor"), 2, Format::Png).unwrap();
        pages.add(1, b"1").unwrap();
        pages.add(2, b"2").unwrap();
        let (dir, files) = pages.finish();
        assert_eq!(dir, d.path().join("rapor (1)"));
        assert_eq!(names(&dir), ["rapor-01.png", "rapor-02.png"]);
        assert_eq!(files.len(), 2);
    }
}
