//! Bırakılan yolları dosya kartlarına çevirme: biçimi bulur ve hedefleri sıralar.

use std::path::{Path, PathBuf};

use pf_core::{detect, has_sound, rank, silent, Format, Kind, Suggestion, TOP_COUNT};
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
            if has_sound(path, d.format) == Some(false) {
                info.targets = silent(info.targets);
            }
            if d.format == Format::Txt && !pf_convert::has_times(path) {
                info.targets.clear();
                info.error = Some("noTimes");
            }
            if let Some(own) = rewritten(path, d.format) {
                info.targets.insert(0, own);
                for (i, t) in info.targets.iter_mut().enumerate() {
                    t.top = i < TOP_COUNT;
                }
                info.error = None;
            }
            if info.targets.is_empty() && info.error.is_none() {
                info.error = Some("notYet");
            }
        }
        Err(e) => info.error = Some(e.code()),
    }
    info
}

/// Harfleri eski bir kodlamada olan altyazıya ya da metne, aynı biçimde UTF-8 olarak yazma seçeneği.
fn rewritten(path: &Path, format: Format) -> Option<Suggestion> {
    let label = match format {
        Format::Srt => "SRT (UTF-8)",
        Format::Vtt => "VTT (UTF-8)",
        Format::Ass => "ASS (UTF-8)",
        Format::Txt => "TXT (UTF-8)",
        _ => return None,
    };
    pf_convert::needs_utf8(path).then_some(Suggestion {
        format,
        label,
        top: true,
    })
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
    fn a_silent_video_offers_sound_last() {
        let d = tempfile::tempdir().unwrap();
        let bx = |name: &[u8; 4], body: &[u8]| {
            [&(body.len() as u32 + 8).to_be_bytes()[..], name, body].concat()
        };
        let track = |kind: &[u8; 4]| {
            let hdlr = bx(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat());
            bx(b"trak", &bx(b"mdia", &hdlr))
        };
        let offers = |tracks: &[&[u8; 4]]| {
            let moov: Vec<u8> = tracks.iter().flat_map(|k| track(k)).collect();
            let p = d.path().join("a.mp4");
            let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
            std::fs::write(&p, [ftyp, bx(b"moov", &moov)].concat()).unwrap();
            let info = inspect(&p, &Usage::in_memory(), 0);
            assert_eq!(info.format, Some(Format::Mp4));
            info.targets
        };
        assert_eq!(offers(&[b"vide", b"soun"])[0].format, Format::Mp3);
        let silent = offers(&[b"vide"]);
        assert_eq!(silent[0].format, Format::Gif);
        assert_eq!(silent.last().unwrap().format.kind(), Kind::Audio);
    }

    #[test]
    fn a_subtitle_with_old_letters_can_be_written_anew() {
        let d = tempfile::tempdir().unwrap();
        let look = |name: &str, bytes: &[u8]| {
            let p = d.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            inspect(&p, &Usage::in_memory(), 0)
        };
        let labels = |i: &FileInfo| i.targets.iter().map(|t| t.label).collect::<Vec<_>>();
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nşarkı, ışık\n";
        let good = look("a.srt", srt.as_bytes());
        assert_eq!((good.kind, good.error), (Some(Kind::Subtitle), None));
        assert_eq!(labels(&good), ["VTT", "TXT", "ASS"]);
        // Windows-1254 ile kaydedilmiş: önce harfleri düzelten seçenek gelir.
        let old = b"1\n00:00:01,000 --> 00:00:02,000\n\xfeark\xfd, \xfd\xfe\xfdk\n";
        let info = look("b.srt", old);
        assert_eq!(labels(&info), ["SRT (UTF-8)", "VTT", "TXT", "ASS"]);
        assert_eq!(info.targets[0].format, Format::Srt);
        let top: Vec<bool> = info.targets.iter().map(|t| t.top).collect();
        assert_eq!(top, [true, true, true, false]);
    }

    #[test]
    fn a_plain_text_needs_times_to_become_subtitles() {
        let d = tempfile::tempdir().unwrap();
        let look = |bytes: &[u8]| {
            let p = d.path().join("a.txt");
            std::fs::write(&p, bytes).unwrap();
            let i = inspect(&p, &Usage::in_memory(), 0);
            (
                i.targets.iter().map(|t| t.label).collect::<Vec<_>>(),
                i.error,
            )
        };
        assert_eq!(look(b"0:01 a\n0:05 b\n"), (vec!["SRT", "VTT", "ASS"], None));
        assert_eq!(look(b"merhaba\n"), (vec![], Some("noTimes")));
        // Harfleri eski olan her metin düzeltilebilir.
        assert_eq!(look(b"\xfeark\xfd s\xf6yle\n"), (vec!["TXT (UTF-8)"], None));
    }

    #[test]
    fn known_but_not_yet_supported() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.rtf");
        std::fs::write(&p, b"{\\rtf1 merhaba}").unwrap();
        let info = inspect(&p, &Usage::in_memory(), 0);
        assert_eq!(info.format, Some(Format::Rtf));
        assert_eq!(info.error, Some("notYet"));
    }

    #[test]
    fn unknown_and_missing() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.log");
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
