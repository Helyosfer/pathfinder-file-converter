//! Bırakılan yolları dosya kartlarına çevirme: biçimi bulur ve hedefleri sıralar.

use std::path::{Path, PathBuf};

use pf_core::{detect, rank, Format, Kind, Suggestion};
use pf_store::Usage;
use serde::Serialize;

/// Bırakılan bir klasörden alınan en çok dosya.
const MAX_FROM_DIR: usize = 500;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub format: Option<Format>,
    pub label: Option<&'static str>,
    pub kind: Option<Kind>,
    pub ext_mismatch: bool,
    pub targets: Vec<Suggestion>,
    /// Dosya dönüştürülemiyorsa nedeni (`unknown`, `empty`, `notYet` …).
    pub error: Option<&'static str>,
}

/// Klasörler bir düzey açılır (gizli dosyalar ve alt klasörler atlanır); yinelenen yollar
/// bir kez alınır.
pub fn expand(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if p.is_dir() {
            let mut files: Vec<PathBuf> = std::fs::read_dir(&p)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .collect();
            files.sort();
            files.truncate(MAX_FROM_DIR);
            out.extend(files);
        } else {
            out.push(p);
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}

pub fn inspect(path: &Path, usage: &Usage, now: u64) -> FileInfo {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let mut info = FileInfo {
        path: path.to_string_lossy().into_owned(),
        name,
        size,
        format: None,
        label: None,
        kind: None,
        ext_mismatch: false,
        targets: Vec::new(),
        error: None,
    };
    if path.to_str().is_none() {
        // Arayüz yolu metin olarak geri gönderir; UTF-8 olmayan yol aynı dosyayı bulamaz.
        info.error = Some("path");
        return info;
    }
    match detect(path) {
        Ok(d) => {
            info.format = Some(d.format);
            info.label = Some(d.format.label());
            info.kind = Some(d.format.kind());
            info.ext_mismatch = d.ext_mismatch;
            info.targets = rank(d.format, |f, t| usage.score(f, t, now));
            if info.targets.is_empty() {
                info.error = Some("notYet");
            }
        }
        Err(e) => info.error = Some(e.code()),
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    #[test]
    fn png_gets_ranked_targets() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.jpg");
        std::fs::write(&p, PNG).unwrap();
        let info = inspect(&p, &Usage::in_memory(), 0);
        assert_eq!(info.format, Some(Format::Png));
        assert!(info.ext_mismatch);
        assert_eq!(info.targets[0].format, Format::Jpeg);
        assert_eq!(info.error, None);
        assert_eq!(info.size, PNG.len() as u64);
        assert_eq!(info.name, "a.jpg");
    }

    #[test]
    fn usage_changes_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        std::fs::write(&p, PNG).unwrap();
        let mut u = Usage::in_memory();
        u.record(Format::Png, Format::Gif, 0).unwrap();
        u.record(Format::Png, Format::Gif, 0).unwrap();
        u.record(Format::Png, Format::Gif, 0).unwrap();
        assert_eq!(inspect(&p, &u, 0).targets[0].format, Format::Gif);
    }

    #[test]
    fn known_but_not_yet_supported() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.docx");
        std::fs::write(
            &p,
            b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
        )
        .unwrap();
        let info = inspect(&p, &Usage::in_memory(), 0);
        assert_eq!(info.format, Some(Format::Docx));
        assert_eq!(info.error, Some("notYet"));
    }

    #[test]
    fn unknown_and_missing() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        std::fs::write(&p, b"merhaba").unwrap();
        assert_eq!(inspect(&p, &Usage::in_memory(), 0).error, Some("unknown"));
        assert_eq!(
            inspect(&d.path().join("yok"), &Usage::in_memory(), 0).error,
            Some("notFound")
        );
    }

    #[test]
    fn folders_expand_one_level() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("b.png"), PNG).unwrap();
        std::fs::write(d.path().join("a.png"), PNG).unwrap();
        std::fs::write(d.path().join(".gizli.png"), PNG).unwrap();
        std::fs::create_dir(d.path().join("alt")).unwrap();
        std::fs::write(d.path().join("alt/c.png"), PNG).unwrap();
        let single = d.path().join("a.png");
        let got = expand(vec![d.path().to_path_buf(), single.clone()]);
        assert_eq!(got, vec![single, d.path().join("b.png")]);
    }
}
