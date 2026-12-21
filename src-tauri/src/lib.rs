mod gpu;
mod inspect;
mod jobs;
pub mod platform;
pub mod scan;
mod support;
pub mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use pf_core::Format;
use pf_store::{Settings, Usage};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::State;

use gpu::{GpuCache, GpuStatus};
use inspect::FileInfo;
use jobs::JobLimit;
use scan::SystemScan;

struct AppState {
    usage: Arc<Mutex<Usage>>,
    jobs: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    /// Aynı anda çalışan dönüşüm sayısı sınırı (`Settings::perf.jobs`); fazlası sırada bekler.
    limit: Arc<JobLimit>,
    settings: Arc<Mutex<Settings>>,
    /// Kullanım sayıları ve ayarların klasörü; bulunamazsa ikisi de yalnızca bellekte tutulur.
    data_dir: Option<PathBuf>,
    cores: u32,
    /// Video için ekran kartı sınamasının sonucu: ilk gerektiğinde bir kez alınır.
    gpu: Arc<GpuCache>,
}

impl AppState {
    fn new() -> Self {
        let data_dir = pf_store::data_dir();
        let cores = scan::cores();
        let usage = data_dir
            .as_deref()
            .map_or_else(Usage::in_memory, Usage::load);
        let settings = data_dir.as_deref().map_or_else(
            || Settings::default().validated(cores),
            |d| Settings::load(d, cores),
        );
        AppState {
            usage: Arc::new(Mutex::new(usage)),
            jobs: Arc::default(),
            limit: JobLimit::new(settings.perf.jobs),
            settings: Arc::new(Mutex::new(settings)),
            data_dir,
            cores,
            gpu: Arc::new(GpuCache::new(worker::gpu_probe)),
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
async fn inspect(state: State<'_, AppState>, paths: Vec<String>) -> Result<Vec<FileInfo>, ()> {
    let usage = state.usage.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let paths = inspect::expand(paths.into_iter().map(PathBuf::from).collect());
        let now = now();
        let usage = lock(&usage);
        paths
            .iter()
            .map(|p| inspect::inspect(p, &usage, now))
            .collect()
    })
    .await
    .map_err(|_| ())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JobResult {
    files: Vec<String>,
    dir: Option<String>,
}

/// Bir dosyayı dönüştürür. İlerleme `on_progress` kanalından 0–1 arası gelir; hata durumunda
/// arayüzün çevirdiği kısa kod döner. `out_dir` verilirse çıktı kaynağın yanına değil oraya
/// yazılır. Ekran kartı ayarı (`hwVideo`) iş sırası gelince ayarlardan okunur; video hedeflerinde
/// sınanmış kart (gerekirse burada ilk kez sınanır) motora geçer, kullanıp kullanmamak motorun kararıdır.
#[tauri::command]
async fn convert(
    state: State<'_, AppState>,
    id: String,
    path: String,
    target: Format,
    out_dir: Option<String>,
    on_progress: Channel<f32>,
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

    let permit = state
        .limit
        .acquire()
        .await
        .ok_or_else(|| "cancelled".to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Err("cancelled".into());
    }
    // İş sınırından geçti: arayüz işin artık sırada değil çalışıyor olduğunu kesin bilsin (ön okuma
    // ve uzun hazırlık geçişlerinde ilk gerçek ilerleme olayı gecikebilir).
    let _ = on_progress.send(0.0);
    let (hw, jobs, keep_metadata) = {
        let settings = lock(&state.settings);
        (
            gpu::hw_video(settings.hw_video, settings.bench_ms),
            settings.perf.jobs,
            settings.keeps_metadata(),
        )
    };

    let src = PathBuf::from(path);
    let usage = state.usage.clone();
    let gpus = state.gpu.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let from = pf_core::detect(&src)
            .map_err(|e| e.code().to_string())?
            .format;
        let last = std::cell::Cell::new(-1.0f32);
        let progress = |p: f32| {
            // Kodlayıcı hatası sonrası işlemci baştan başlayabilir.
            if p == 0.0 || p >= 1.0 || p - last.get() >= 0.01 {
                last.set(p);
                let _ = on_progress.send(p);
            }
        };
        let gpu = gpus.for_job(hw, target);
        // Akış kopyasında ve hafif içerikte CPU iznini koru. Motor GPU
        // kilidini alınca sıradaki işe yer aç. Ek izin iş bitene kadar kalır.
        let mut cpu = Some(permit);
        let mut extra = None;
        let out = worker::convert_notifying(
            &src,
            target,
            out_dir.as_deref(),
            &cancel,
            &progress,
            hw,
            gpu,
            keep_metadata,
            || {
                if extra.is_none() {
                    extra = gpus.extra(jobs, scan::memory_mb());
                    if extra.is_some() {
                        cpu.take();
                    }
                }
            },
        )?;
        // Sıralama tercihinin yazılamaması dönüşümü başarısız saymaz.
        let _ = lock(&usage).record(from, target, now());
        Ok(JobResult {
            files: out
                .files
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            dir: out.dir.map(|d| d.to_string_lossy().into_owned()),
        })
    })
    .await
    .map_err(|_| "internal".to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CompressResult {
    file: String,
    before: u64,
    after: u64,
    method: pf_convert::Method,
}

/// Bir resmi ya da PDF'i en çok `max_bytes` bayta küçültür (`to` yoksa biçimi korunur; PDF'te
/// yalnızca sayfa resimleri yeniden sıkıştırılır). Arama süresi ayarlardaki `perf.compressSeconds`.
/// Hata kodları `convert`'tekiler ile `alreadySmall`, `cannotReach` ve (imzalı PDF) `signed`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn compress(
    state: State<'_, AppState>,
    id: String,
    path: String,
    max_bytes: u64,
    to: Option<Format>,
    out_dir: Option<String>,
    on_progress: Channel<f32>,
) -> Result<CompressResult, String> {
    let out_dir = out_dir_arg(out_dir)?;
    if max_bytes == 0 {
        return Err("internal".into());
    }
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
    // İş sınırından geçti: arayüz işin artık sırada değil çalışıyor olduğunu kesin bilsin (ön okuma
    // ve uzun hazırlık geçişlerinde ilk gerçek ilerleme olayı gecikebilir).
    let _ = on_progress.send(0.0);
    let (budget, keep_metadata) = {
        let settings = lock(&state.settings);
        (settings.perf.compress_seconds, settings.keeps_metadata())
    };

    let src = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        let last = std::cell::Cell::new(-1.0f32);
        let progress = |p: f32| {
            if p >= 1.0 || p - last.get() >= 0.01 {
                last.set(p);
                let _ = on_progress.send(p);
            }
        };
        let c = worker::compress(
            &src,
            to,
            max_bytes,
            out_dir.as_deref(),
            budget,
            keep_metadata,
            &cancel,
            &progress,
        )?;
        Ok(CompressResult {
            file: c.file.to_string_lossy().into_owned(),
            before: c.before,
            after: c.after,
            method: c.method,
        })
    })
    .await
    .map_err(|_| "internal".to_string())?
}

/// Kayıt yeri: mutlak yol ve var olan bir klasör olmalı. Değilse `write` (klasör yok ya da
/// kullanılamıyor); klasör var ama yazılamıyorsa hata dönüşüm sırasında `readOnly` olarak gelir.
fn out_dir_arg(dir: Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(dir) = dir else { return Ok(None) };
    let p = PathBuf::from(dir);
    if p.is_absolute() && p.is_dir() {
        Ok(Some(p))
    } else {
        Err("write".into())
    }
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    lock(&state.settings).clone()
}

/// Ayarları doğrulayıp kaydeder ve döner. İş sayısı hemen uygulanır (çalışan işler kesilmez).
/// Dosya yazılamazsa hiçbir şey değişmez ve kısa kod döner (`readOnly`, `noSpace`, `write`).
#[tauri::command]
async fn save_settings(state: State<'_, AppState>, settings: Settings) -> Result<Settings, String> {
    let (store, dir, limit, cores) = (
        state.settings.clone(),
        state.data_dir.clone(),
        state.limit.clone(),
        state.cores,
    );
    tauri::async_runtime::spawn_blocking(move || {
        store_settings(&store, dir.as_deref(), &limit, cores, settings)
    })
    .await
    .map_err(|_| "internal".to_string())?
}

fn store_settings(
    store: &Mutex<Settings>,
    dir: Option<&Path>,
    limit: &JobLimit,
    cores: u32,
    new: Settings,
) -> Result<Settings, String> {
    let new = new.validated(cores);
    // Kilit yazma boyunca tutulur: art arda iki kayıt birbirini ezmez.
    let mut cur = lock(store);
    if let Some(dir) = dir {
        new.save(dir).map_err(|e| io_code(&e).to_string())?;
    }
    limit.set(new.perf.jobs);
    *cur = new.clone();
    Ok(new)
}

fn io_code(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind::*;
    match e.kind() {
        PermissionDenied | ReadOnlyFilesystem => "readOnly",
        StorageFull | QuotaExceeded => "noSpace",
        _ => "write",
    }
}

/// Bilgisayarı tarar ve performans düzeyi önerir. Hız ölçümü işçi süreçte çalışır (~1 sn).
#[tauri::command]
async fn scan_system() -> Result<SystemScan, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let cores = scan::cores();
        let memory_mb = scan::memory_mb();
        let bench_ms = worker::bench()?;
        Ok(SystemScan {
            cores,
            memory_mb,
            bench_ms,
            recommended: scan::recommend(cores, memory_mb, bench_ms),
        })
    })
    .await
    .map_err(|_| "internal".to_string())?
}

/// Video için ekran kartı durumu: `{ available, name?, api? }`. İlk çağrıda sınar (işçi süreçte,
/// ~0,1–0,2 sn), sonra ana süreçte saklanan sonucu döner. Sınama başarısızsa `available: false`.
#[tauri::command]
async fn gpu_status(state: State<'_, AppState>) -> Result<GpuStatus, ()> {
    let gpus = state.gpu.clone();
    Ok(tauri::async_runtime::spawn_blocking(move || gpus.status())
        .await
        .unwrap_or_else(|_| GpuStatus::unavailable()))
}

/// Kayıt yeri için klasör seçme penceresi; vazgeçilirse `None`.
#[tauri::command]
async fn pick_folder(window: tauri::Window) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(&window)
        .pick_folder(move |f| {
            let _ = tx.send(f);
        });
    let path = rx.await.ok()??.into_path().ok()?;
    Some(path.to_string_lossy().into_owned())
}

#[tauri::command]
fn cancel(state: State<'_, AppState>, id: String) {
    if let Some(flag) = lock(&state.jobs).get(&id) {
        flag.store(true, Ordering::Relaxed);
    }
}

/// Derleme zamanı sürüm numarası (`Cargo.toml`).
#[tauri::command]
fn app_version() -> &'static str {
    support::VERSION
}

/// Yalnızca sabit izin listesindeki destek/hakkında adresini sistem tarayıcısında açar.
#[tauri::command]
fn open_support_link(app: tauri::AppHandle, kind: support::SupportLink) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(support::url_for(kind), None::<&str>)
        .map_err(|_| "open".to_string())
}

struct Cleanup<F: FnMut()>(F);

impl<F: FnMut()> Drop for Cleanup<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Önceki bir çökme ya da elektrik kesintisinden kalan geçici dosyalar: yalnızca sahibi ölmüş
    // defterlerde kayıtlı olanlar silinir (açılışı bekletmemek için ayrı iş parçacığında).
    if let Some(d) = pf_store::data_dir() {
        std::thread::spawn(move || {
            let _ = worker::sweep_stale_temps(&d);
        });
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            inspect,
            thumbnail,
            convert,
            compress,
            cancel,
            get_settings,
            save_settings,
            scan_system,
            gpu_status,
            pick_folder,
            app_version,
            open_support_link
        ])
        .run(tauri::generate_context!())
        .expect("uygulama başlatılamadı");
}

#[tauri::command]
async fn thumbnail(state: State<'_, AppState>, path: String) -> Result<tauri::ipc::Response, ()> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    if !lock(&state.settings).thumbnails {
        return Err(());
    }
    let permit = SLOT.try_acquire().map_err(|_| ())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        pf_convert::thumbnail(Path::new(&path))
            .map(tauri::ipc::Response::new)
            .ok_or(())
    })
    .await
    .map_err(|_| ())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_store::{HwVideo, PerfLevel};

    #[test]
    fn out_dir_must_be_an_absolute_existing_folder() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(out_dir_arg(None), Ok(None));
        let ok = d.path().to_string_lossy().into_owned();
        assert_eq!(out_dir_arg(Some(ok)), Ok(Some(d.path().to_path_buf())));
        let file = d.path().join("dosya");
        std::fs::write(&file, b"x").unwrap();
        for bad in [
            "goreli/klasor".to_string(),
            String::new(),
            d.path().join("yok").to_string_lossy().into_owned(),
            file.to_string_lossy().into_owned(),
        ] {
            assert_eq!(out_dir_arg(Some(bad)), Err("write".to_string()));
        }
    }

    #[test]
    fn saving_settings_validates_persists_and_applies_jobs() {
        let d = tempfile::tempdir().unwrap();
        let store = Mutex::new(Settings::default());
        let limit = JobLimit::new(1);
        let mut s = Settings::default();
        s.perf.level = PerfLevel::High;
        s.perf.jobs = 1;
        s.output_dir = Some("goreli".into());
        s.hw_video = HwVideo::Off;
        let saved = store_settings(&store, Some(d.path()), &limit, 6, s).unwrap();
        assert_eq!(saved.perf.jobs, 5);
        assert_eq!(saved.hw_video, HwVideo::Off);
        assert_eq!(saved.output_dir, None);
        assert_eq!(limit.limit(), 5);
        assert_eq!(*lock(&store), saved);
        assert_eq!(Settings::load(d.path(), 6), saved);
    }

    #[test]
    fn failed_save_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        // Klasörün yerinde bir dosya var: ayar dosyası yazılamaz.
        let blocked = d.path().join("veri");
        std::fs::write(&blocked, b"x").unwrap();
        let store = Mutex::new(Settings::default());
        let limit = JobLimit::new(1);
        let mut s = Settings::default();
        s.perf.level = PerfLevel::Medium;
        let r = store_settings(&store, Some(&blocked), &limit, 8, s);
        assert!(r.is_err(), "{r:?}");
        assert_eq!(limit.limit(), 1);
        assert_eq!(*lock(&store), Settings::default());
    }
}
