//! E-kitap ayarları: pencerenin ilk hâli, kapak önizlemesi ve ayarlı dönüşüm. Belge de resim de
//! yalnız işçi süreçte açılır.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use pf_convert::{EbookCover, EbookOptions, EbookPreview};
use pf_core::{output_name, Format};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::State;
use tokio::sync::Semaphore;

use crate::worker::{self, Job, Reply};
use crate::{lock, now, out_dir_arg, AppState, Cleanup, JobEvent, JobResult};

/// Pencere için yapılan okumaların sınırı; bu sürede bitmeyen işçi durdurulur.
const PATIENCE: Duration = Duration::from_secs(60);

/// Pencere için belge ya da resim okur. İş sınırına girmez (kişi uzun bir videoyu beklemesin); aynı
/// anda en çok iki okuma sürer.
async fn look(job: Job) -> Result<Reply, String> {
    static SLOTS: Semaphore = Semaphore::const_new(2);
    let slot = SLOTS.acquire().await.map_err(|_| "internal".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let mut cmd = Command::new(std::env::current_exe().map_err(|_| "internal")?);
        cmd.arg(worker::FLAG);
        worker::run_with(cmd, &job, &AtomicBool::new(false), &|_| {}, PATIENCE)
    })
    .await
    .map_err(|_| "internal".to_string())?
}

#[derive(Serialize)]
pub(crate) struct Opening {
    #[serde(flatten)]
    preview: EbookPreview,
    /// Kitap şimdi yazılsa alacağı ad.
    file: String,
}

/// Belgeden önerilen ad, yazar, dil, kapak ve bölümler; kitabın alacağı dosya adı.
#[tauri::command]
pub(crate) async fn ebook_preview(
    path: String,
    out_dir: Option<String>,
) -> Result<Opening, String> {
    let src = PathBuf::from(path);
    let file = next_name(&src, out_dir.as_deref().map(Path::new));
    match look(Job::EbookPreview { src }).await? {
        Reply::EbookPreview(preview) => Ok(Opening { preview, file }),
        _ => Err("internal".into()),
    }
}

/// Var olan dosyanın üzerine yazılmaz: `hikaye.epub` doluysa `hikaye (1).epub`.
fn next_name(src: &Path, out_dir: Option<&Path>) -> String {
    let stem = src.file_stem().unwrap_or_default();
    let dir = out_dir.or(src.parent()).unwrap_or(Path::new(""));
    let taken = |n: &u32| {
        let there = dir.join(output_name(stem, Format::Epub, *n));
        there.symlink_metadata().is_ok()
    };
    let n = (0..9999).find(|n| !taken(n)).unwrap_or(0);
    output_name(stem, Format::Epub, n)
        .to_string_lossy()
        .into_owned()
}

/// Kapak olarak seçilen resmin küçük hâli ve boyu.
#[tauri::command]
pub(crate) async fn ebook_cover(path: String) -> Result<EbookCover, String> {
    match look(Job::EbookCover { src: path.into() }).await? {
        Reply::EbookCover(c) => Ok(c),
        _ => Err("internal".into()),
    }
}

/// Belgeyi verilen ayarlarla e-kitaba çevirir. İlerleme, iptal, iş sınırı ve hata kodları
/// `convert`teki gibidir; ek olarak `cover` (kapak resmi açılamadı).
#[tauri::command]
pub(crate) async fn create_ebook(
    state: State<'_, AppState>,
    id: String,
    path: String,
    options: EbookOptions,
    out_dir: Option<String>,
    on_progress: Channel<JobEvent>,
) -> Result<JobResult, String> {
    let out_dir = out_dir_arg(out_dir)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = lock(&state.jobs);
        if jobs.contains_key(&id) {
            return Err("busy".into());
        }
        jobs.insert(id.clone(), cancel.clone());
    }
    let jobs = state.jobs.clone();
    let _cleanup = Cleanup(move || {
        lock(&jobs).remove(&id);
    });
    let _permit = state
        .limit
        .acquire()
        .await
        .ok_or_else(|| "cancelled".to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let _ = on_progress.send(JobEvent::Progress(0.0));

    let src = PathBuf::from(path);
    let usage = state.usage.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let job = Job::Ebook {
            src: src.clone(),
            out_dir,
            options,
        };
        let progress = |p: f32| {
            let _ = on_progress.send(JobEvent::Progress(p));
        };
        let Reply::Converted(out) = worker::run(&job, &cancel, &progress)? else {
            return Err("internal".into());
        };
        // Sıralama tercihinin yazılamaması dönüşümü başarısız saymaz.
        if let Ok(d) = pf_core::detect(&src) {
            let _ = lock(&usage).record(d.format, Format::Epub, now());
        }
        Ok(JobResult {
            files: out
                .files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            dir: None,
            notes: out.notes,
        })
    })
    .await
    .map_err(|_| "internal".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_promised_name_is_the_one_the_book_gets() {
        let d = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let src = d.path().join("gece.treni.docx");
        assert_eq!(next_name(&src, None), "gece.treni.epub");
        for (made, next) in [
            ("gece.treni.epub", "gece.treni (1).epub"),
            ("gece.treni (1).epub", "gece.treni (2).epub"),
        ] {
            std::fs::write(d.path().join(made), "").unwrap();
            assert_eq!(next_name(&src, None), next);
        }
        assert_eq!(next_name(&src, Some(other.path())), "gece.treni.epub");
    }

    /// Arayüz tek nesne bekler: önerilerin alanları ve dosya adı yan yana.
    #[test]
    fn the_window_gets_one_flat_object() {
        let preview = EbookPreview {
            title: "Ad".into(),
            author: None,
            language: "tr".into(),
            own_cover: true,
            cover: None,
            chapters: Default::default(),
        };
        let file = "a.epub".into();
        assert_eq!(
            serde_json::to_value(Opening { preview, file }).unwrap(),
            serde_json::json!({
                "title": "Ad", "author": null, "language": "tr", "ownCover": true, "cover": null,
                "chapters": {}, "file": "a.epub"
            })
        );
    }
}
