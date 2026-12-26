pub mod components;
mod ebook;
mod gpu;
mod gpu_queue;
mod inspect;
mod jobs;
mod pdf;
pub mod platform;
pub mod scan;
mod support;
pub mod worker;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pf_core::Format;
use pf_store::{Settings, Usage};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{Manager, State};

use gpu::{GpuCache, GpuStatus};
use gpu_queue::GpuQueue;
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
    /// Ekran kartını bekleyen işlerin sırası.
    gpu_queue: Arc<GpuQueue>,
    /// İsteğe bağlı OpenH264 bileşeni: süren indirme, son hata, kullanım sayacı.
    openh264: Arc<components::commands::Openh264Runtime>,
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
        let limit = JobLimit::new(settings.perf.jobs);
        let gpu = Arc::new(GpuCache::new(worker::gpu_probe));
        AppState {
            usage: Arc::new(Mutex::new(usage)),
            jobs: Arc::default(),
            limit: limit.clone(),
            settings: Arc::new(Mutex::new(settings)),
            data_dir,
            cores,
            gpu: gpu.clone(),
            gpu_queue: Arc::new(GpuQueue::new(limit, gpu)),
            openh264: Arc::default(),
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Dönüşüm işlerine verilecek OpenH264 bileşeninin yolu: yalnızca bileşen kurulu **ve** etkinse
/// (`docs/OPENH264-ARCHITECTURE.md` §3.3–3.4). Yoksa H.264 CPU kodlaması `needsH264` ile biter.
/// H.264 kodlaması gerekebilecek hedeflerde (MP4, MOV, MKV), bileşen kurulu, etkin ve sağlamsa
/// kurulu dosyanın yolu ve iş boyunca tutulan kullanım bekçisi (kaldırma bu sürede reddedilir).
/// İşçi dosyayı ayrıca mühürlü belleğe kopyalayıp hash'ini yeniden denetler.
fn openh264_for_jobs(
    state: &AppState,
    target: Format,
) -> Option<(PathBuf, components::openh264::UseGuard)> {
    if !matches!(target, Format::Mp4 | Format::Mov | Format::Mkv) {
        return None;
    }
    let data = pf_store::data_dir()?;
    let settings = lock(&state.settings).clone();
    components::openh264::usable_path(&data, &settings).map(|p| (p, state.openh264.uses.acquire()))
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
        // Kopyası: dosyalara bakılırken biten bir dönüşümün sonucu kilidi beklemesin.
        let usage = lock(&usage).clone();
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
    /// `row.notes.<kod>`: çıktıda olmayan ya da değişen şeyler.
    notes: Vec<String>,
}

/// `convert`'in kanalından giden olay: ilerleme (0–1 arası sayı) ya da iş ekran kartı sırasını
/// beklemeye başladığında `"gpuWaiting"`. Beklemenin bittiğini sonraki ilerleme sayısı bildirir.
#[derive(Clone, Copy, Serialize)]
#[serde(untagged)]
enum JobEvent {
    Progress(f32),
    State(&'static str),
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
    let _ = on_progress.send(JobEvent::Progress(0.0));
    let (hw, jobs, keep_metadata) = {
        let settings = lock(&state.settings);
        (
            gpu::hw_video(settings.hw_video, settings.bench_ms),
            settings.perf.jobs,
            settings.keeps_metadata(),
        )
    };

    let openh264 = openh264_for_jobs(&state, target);
    let src = PathBuf::from(path);
    let usage = state.usage.clone();
    let request = gpu_queue::Request {
        hw,
        target,
        jobs,
        memory_mb: scan::memory_mb(),
        cancel: cancel.clone(),
    };
    // Sırada beklerken ve kart yeniden denenirken aynı iş; olaylar tek kanaldan sırayla gider.
    let waiting = Arc::new(AtomicBool::new(false));
    let events = on_progress.clone();
    let shown = waiting.clone();
    let on_wait = move || {
        if !shown.swap(true, Ordering::Relaxed) {
            let _ = events.send(JobEvent::State("gpuWaiting"));
        }
    };
    let told = on_wait.clone();
    let work = move |attempt: gpu_queue::Attempt, event: &mut dyn FnMut(worker::GpuEvent)| {
        let from = pf_core::detect(&src)
            .map_err(|e| e.code().to_string())?
            .format;
        let last = std::cell::Cell::new(-1.0f32);
        let progress = |p: f32| {
            // Kodlayıcı hatası sonrası işlemci baştan başlayabilir.
            if p == 0.0 || p >= 1.0 || p - last.get() >= 0.01 {
                last.set(p);
                waiting.store(false, Ordering::Relaxed);
                let _ = on_progress.send(JobEvent::Progress(p));
            }
        };
        let out = worker::convert_notifying(
            &src,
            target,
            out_dir.as_deref(),
            &cancel,
            &progress,
            hw,
            attempt.gpu.as_ref(),
            keep_metadata,
            openh264.as_ref().map(|(p, _)| p.as_path()),
            attempt.when_busy,
            |e| {
                match e {
                    worker::GpuEvent::Waiting => told(),
                    worker::GpuEvent::Started if waiting.load(Ordering::Relaxed) => progress(0.0),
                    worker::GpuEvent::Started => {}
                }
                event(e);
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
            notes: out.notes,
        })
    };
    state.gpu_queue.run(permit, request, on_wait, work).await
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
/// Hareketli GIF hareketli kalır. Hata kodları `convert`'tekiler ile `alreadySmall`, `cannotReach`,
/// `signed` (imzalı PDF), `manyPages` (çok sayfalı TIFF) ve `animated` (hareketi korunamayan resim).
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
    let mut new = new.validated(cores);
    // Kilit yazma boyunca tutulur: art arda iki kayıt birbirini ezmez.
    let mut cur = lock(store);
    // OpenH264 anahtarı yalnızca kendi komutlarıyla değişir (`openh264_set_enabled`, indirme,
    // kaldırma): genel ayar kaydı onu ne açar ne kapatır (alanı bilmeyen arayüz sürümü dahil).
    new.openh264_enabled = cur.openh264_enabled;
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

/// Video için ekran kartı durumu: `{ available, busy?, name?, api? }`. İlk çağrıda sınar (işçi süreçte,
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
    // Yarım kalmış bileşen kurulumlarının geçici dosyaları da (kurulum kilidi boşsa). Ağa çıkmaz,
    // bileşen dizini yoksa hiçbir şey oluşturmaz.
    if let Some(d) = pf_store::data_dir() {
        std::thread::spawn(move || {
            let _ = worker::sweep_stale_temps(&d);
            let _ = components::openh264::sweep_stale(&components::openh264::component_dir(&d));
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
            pdf::pdf_info,
            pdf::pdf_thumbs,
            pdf::pdf_save,
            pick_folder,
            app_version,
            open_support_link,
            ebook::ebook_preview,
            ebook::ebook_cover,
            ebook::create_ebook,
            components::commands::openh264_status,
            components::commands::openh264_download,
            components::commands::openh264_cancel,
            components::commands::openh264_set_enabled,
            components::commands::openh264_remove,
            components::commands::openh264_license
        ])
        .build(tauri::generate_context!())
        .expect("uygulama başlatılamadı")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                stop_jobs(&app.state::<AppState>().jobs, Duration::from_secs(5));
            }
        });
}

/// Uygulama kapanırken süren işleri durdurur ve yarım dosyalarını silmelerini bekler. `patience`
/// dolarsa kalanlar bir sonraki açılışta silinir.
fn stop_jobs(jobs: &Mutex<HashMap<String, Arc<AtomicBool>>>, patience: Duration) {
    let end = Instant::now() + patience;
    loop {
        {
            let jobs = lock(jobs);
            jobs.values().for_each(|f| f.store(true, Ordering::Relaxed));
            if jobs.is_empty() || Instant::now() >= end {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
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
    fn saving_settings_never_changes_the_openh264_switch() {
        let d = tempfile::tempdir().unwrap();
        let limit = JobLimit::new(1);
        // Kapalıyken arayüzden `true` gelse de açılmaz.
        let store = Mutex::new(Settings::default());
        let s = Settings {
            openh264_enabled: true,
            ..Settings::default()
        };
        let saved = store_settings(&store, Some(d.path()), &limit, 4, s).unwrap();
        assert!(!saved.openh264_enabled);
        assert!(!Settings::load(d.path(), 4).openh264_enabled);
        // Açıkken alanı bilmeyen (varsayılan `false` gönderen) arayüz kapatmaz.
        let store = Mutex::new(Settings {
            openh264_enabled: true,
            ..Settings::default()
        });
        let saved = store_settings(&store, Some(d.path()), &limit, 4, Settings::default()).unwrap();
        assert!(saved.openh264_enabled);
        assert!(Settings::load(d.path(), 4).openh264_enabled);
    }

    #[test]
    fn closing_the_app_stops_the_jobs_and_waits_for_them() {
        let jobs: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
        stop_jobs(&jobs, Duration::from_secs(60));
        let flag = Arc::new(AtomicBool::new(false));
        lock(&jobs).insert("a".into(), flag.clone());
        let (all, stop) = (jobs.clone(), flag.clone());
        let job = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            lock(&all).remove("a");
        });
        stop_jobs(&jobs, Duration::from_secs(60));
        assert!(lock(&jobs).is_empty());
        job.join().unwrap();
        // Durmayan iş kapanışı sonsuza dek bekletmez.
        lock(&jobs).insert("b".into(), Arc::default());
        let t = Instant::now();
        stop_jobs(&jobs, Duration::from_millis(100));
        assert!(t.elapsed() < Duration::from_secs(5) && !lock(&jobs).is_empty());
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
