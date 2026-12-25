//! PDF sayfa aracının komutları (`pf_convert::pdf_pages`). Her PDF yalnızca işçi süreçte açılır:
//! sayfa listesi, küçük resimler ve kayıt ayrı işlerdir.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use pf_convert::pdf_pages::{Info, Mode, PageRef};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::State;
use tokio::sync::Semaphore;

use crate::{lock, out_dir_arg, worker, AppState, Cleanup, JobResult};

/// Aynı anda açılan belge ve küçük resim işi. Dönüşümlerin iş sınırından bağımsızdır: düzenleyici,
/// arkada süren bir video yüzünden boş kalmaz.
static READS: Semaphore = Semaphore::const_new(2);
static DRAWS: Semaphore = Semaphore::const_new(1);

/// Belgenin sayfaları, boyutları ve imzası.
#[tauri::command]
pub(crate) async fn pdf_info(path: String) -> Result<Info, String> {
    let _permit = READS.acquire().await.map_err(|_| "internal")?;
    blocking(move || worker::pdf_info(Path::new(&path))).await
}

/// Bir sayfanın küçük resmi; çizilemeyen sayfada `src` yoktur.
#[derive(Clone, Serialize)]
pub(crate) struct Thumb {
    page: u32,
    src: Option<String>,
}

/// Sayfaların küçük resimleri; hazır olan `on_thumb`'dan hemen gider. `id` ile iptal edilebilir.
#[tauri::command]
pub(crate) async fn pdf_thumbs(
    state: State<'_, AppState>,
    id: String,
    path: String,
    pages: Vec<u32>,
    side: u32,
    on_thumb: Channel<Thumb>,
) -> Result<(), String> {
    let (cancel, _cleanup) = register(&state, id)?;
    let _permit = DRAWS.acquire().await.map_err(|_| "internal")?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    blocking(move || {
        worker::pdf_thumbs(Path::new(&path), pages, side, &cancel, |page, jpeg| {
            let src = jpeg.map(|j| format!("data:image/jpeg;base64,{j}"));
            let _ = on_thumb.send(Thumb { page, src });
        })
    })
    .await
}

/// Sayfaları tek PDF'e (`single`) ya da sayfa başına bir PDF'e (`each`) kaydeder. Çıktı ilk kaynağın
/// adını alır. `stamps`: kaynakların `pdf_info`'dan gelen damgaları.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn pdf_save(
    state: State<'_, AppState>,
    id: String,
    sources: Vec<String>,
    stamps: Vec<String>,
    pages: Vec<PageRef>,
    mode: Mode,
    out_dir: Option<String>,
    on_progress: Channel<f32>,
) -> Result<JobResult, String> {
    let out_dir = out_dir_arg(out_dir)?;
    let (cancel, _cleanup) = register(&state, id)?;
    let _permit = state.limit.acquire().await.ok_or("cancelled")?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    let _ = on_progress.send(0.0);
    let keep_metadata = lock(&state.settings).keeps_metadata();
    blocking(move || {
        let last = std::cell::Cell::new(-1.0f32);
        let progress = |p: f32| {
            if p >= 1.0 || p - last.get() >= 0.01 {
                last.set(p);
                let _ = on_progress.send(p);
            }
        };
        let job = worker::Job::PdfPages {
            sources: sources.into_iter().map(PathBuf::from).collect(),
            stamps,
            pages,
            mode,
            out_dir,
            keep_metadata,
        };
        let out = worker::pdf_pages(&job, &cancel, &progress)?;
        Ok(JobResult {
            files: out
                .files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            dir: out.dir.map(|d| d.to_string_lossy().into_owned()),
            notes: out.notes,
        })
    })
    .await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "internal".to_string())?
}

/// İşi iptal edilebilir kılar; bekçi bırakılınca kayıt silinir.
fn register(
    state: &AppState,
    id: String,
) -> Result<(Arc<AtomicBool>, Cleanup<impl FnMut()>), String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut jobs = lock(&state.jobs);
    if jobs.contains_key(&id) {
        return Err("busy".into());
    }
    jobs.insert(id.clone(), cancel.clone());
    drop(jobs);
    let jobs = state.jobs.clone();
    Ok((
        cancel,
        Cleanup(move || {
            lock(&jobs).remove(&id);
        }),
    ))
}
