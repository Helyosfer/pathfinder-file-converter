//! Her dönüşüm ayrı bir süreçte çalışır: uygulama kendini `--pf-worker` ile yeniden başlatır.
//!
//! Neden: çözücüler (zune-heic, hayro, libwebp …) bozuk bir dosyada donabilir ya da
//! çökebilir. Donan bir iş parçacığı dışarıdan durdurulamaz; ayrı bir süreç ise öldürülebilir.
//! Böylece iptal her zaman anında çalışır, sessiz kalan iş zaman aşımına uğrar, çöken
//! çözücü uygulamayı düşürmez. İşçi öldürülürse yarım kalan dosyaları ana süreç temizler.
//!
//! Konuşma biçimi: ana süreç standart girdiye tek satır JSON (`Job`) yazar; işin türü `op`
//! alanındadır (`convert`, `compress`, `bench`; yeni işler buraya eklenir). İşçi standart çıktıya satır
//! satır JSON (`Msg`) yazar. Standart çıktıya başka hiçbir şey yazılmaz (panik iletileri
//! standart hataya gider).

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use pf_convert::pdf_pages::{Info, Mode, PageRef};
use pf_convert::{EbookCover, EbookOptions, EbookPreview, Gpu, HwVideo, SlotError, WhenBusy};
use pf_core::Format;
use serde::{Deserialize, Serialize};

pub const FLAG: &str = "--pf-worker";

/// Bu kadar süre ilerleme gelmezse iş donmuş sayılır. En uzun tek adım, büyük bir
/// fotoğrafın AVIF'e kodlanmasıdır (48 MP'de birkaç on saniye).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// İşçiye verilen iş.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Job {
    /// Paketlenen kodlayıcıyla kısa bir donanım sınaması yapar.
    #[serde(rename = "gpu_probe")]
    GpuProbe,
    /// `src`'yi `to` biçimine çevirir; `out_dir` yoksa kaynağın yanına yazar.
    Convert {
        src: PathBuf,
        to: Format,
        #[serde(default)]
        out_dir: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hw_video: Option<HwVideo>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gpu: Option<Gpu>,
        /// Konum, cihaz ve tarih bilgileri çıktıya taşınsın mı (gelişmiş mod). Yoksa `false`.
        #[serde(default, skip_serializing_if = "is_false")]
        keep_metadata: bool,
        /// Kurulu ve etkin OpenH264 bileşeninin yolu (`docs/OPENH264-ARCHITECTURE.md` §3.4).
        /// İşçi dosyayı doğrulayıp mühürlü memfd'ye alır; yoksa H.264 CPU kodlaması `needsH264`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        openh264: Option<PathBuf>,
        /// Ekran kartı doluyken bileşensiz iş: `wait` (yoksa da bu) işçide bekler, `report` ve
        /// `defer` `gpuBusy` ile hemen döner (sıra ana süreçte, `gpu_queue.rs`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when_busy: Option<WhenBusy>,
    },
    /// `src` resmini en çok `max_bytes` bayta sığdırır (`pf_convert::compress`); `to` yoksa
    /// biçim korunur. Arama süresi `budget_secs` saniye.
    Compress {
        src: PathBuf,
        #[serde(default)]
        to: Option<Format>,
        max_bytes: u64,
        #[serde(default)]
        out_dir: Option<PathBuf>,
        budget_secs: u32,
        #[serde(default, skip_serializing_if = "is_false")]
        keep_metadata: bool,
    },
    /// PDF'in sayfaları, boyutları ve imzası (`pf_convert::pdf_pages::info`).
    #[serde(rename = "pdf_info")]
    PdfInfo { src: PathBuf },
    /// PDF sayfalarının küçük resimleri: uzun kenar `side` piksel, her biri hazır olunca gelir.
    #[serde(rename = "pdf_thumbs")]
    PdfThumbs {
        src: PathBuf,
        pages: Vec<u32>,
        side: u32,
    },
    /// Sayfaları tek PDF'e ya da ayrı PDF'lere yazar (`pf_convert::pdf_pages::assemble`).
    #[serde(rename = "pdf_pages")]
    PdfPages {
        sources: Vec<PathBuf>,
        /// Kaynakların `Info::stamp`'leri: sayfaları listelendikten sonra değişen dosya kaydedilmez.
        #[serde(default)]
        stamps: Vec<String>,
        pages: Vec<PageRef>,
        mode: Mode,
        #[serde(default)]
        out_dir: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "is_false")]
        keep_metadata: bool,
    },
    /// Bilgisayar taramasının hız ölçümü (`scan::bench`).
    Bench,
    /// `src` belgesini verilen ayarlarla e-kitaba çevirir (`ebook.rs`). Ayarsız e-kitap `Convert`tir.
    Ebook {
        src: PathBuf,
        #[serde(default)]
        out_dir: Option<PathBuf>,
        #[serde(default)]
        options: EbookOptions,
    },
    /// E-kitap ayarlarının ilk hâli: öneriler ve bölümler.
    #[serde(rename = "ebook_preview")]
    EbookPreview { src: PathBuf },
    /// Kapak olarak seçilen `src` resminin küçük hâli.
    #[serde(rename = "ebook_cover")]
    EbookCover { src: PathBuf },
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Bu hedefe dönüşüm libopenh264 ile H.264 kodlayabilir mi (MP4/MOV/MKV'ye yeniden kodlama).
fn may_encode_h264(to: Format) -> bool {
    matches!(to, Format::Mp4 | Format::Mov | Format::Mkv)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Msg {
    Gpu(Option<Gpu>),
    GpuStarted,
    /// Ekran kartı sırası bekleniyor; beklerken yinelenir.
    GpuWaiting,
    Progress(f32),
    Dir(PathBuf),
    Done {
        files: Vec<PathBuf>,
        dir: Option<PathBuf>,
        /// Çıktıya girmeyen ya da değişen şeylerin kodları.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    },
    Compressed(Compressed),
    PdfInfo(Info),
    /// Küçük resim (base64 JPEG); sayfa çizilemediyse `jpeg` yoktur.
    Thumb {
        page: u32,
        jpeg: Option<String>,
    },
    /// Bütün küçük resimler gönderildi.
    Drawn,
    /// Ölçüm süresi (ms).
    Bench(u64),
    EbookPreview(EbookPreview),
    EbookCover(EbookCover),
    Failed(String),
}

/// İşçinin ekran kartıyla ilgili bildirimi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuEvent {
    /// Sıra bekleniyor (yinelenir).
    Waiting,
    /// Yuva alındı, donanım denemesi başlıyor.
    Started,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub files: Vec<PathBuf>,
    pub dir: Option<PathBuf>,
    pub notes: Vec<String>,
}

/// Küçültmenin sonucu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Compressed {
    pub file: PathBuf,
    pub before: u64,
    pub after: u64,
    pub method: pf_convert::Method,
}

/// İşçinin başarılı yanıtı.
#[derive(Debug, PartialEq)]
pub enum Reply {
    Gpu(Option<Gpu>),
    Converted(Outcome),
    Compressed(Compressed),
    PdfInfo(Info),
    Drawn,
    Bench { ms: u64 },
    EbookPreview(EbookPreview),
    EbookCover(EbookCover),
}

// ---------------------------------------------------------------- işçi tarafı

/// `main.rs`'in ilk işi: işçi kipindeyse işi yapıp çıkış kodunu döner, değilse `None`.
pub fn maybe_run() -> Option<i32> {
    if std::env::args_os().nth(1).as_deref() != Some(FLAG.as_ref()) {
        return None;
    }
    // Ana süreç ölürse (uygulama kapanırsa) işçi de ölür; arkada sahipsiz iş kalmaz.
    #[cfg(target_os = "linux")]
    {
        let _ =
            rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL));
    }
    #[cfg(target_os = "linux")]
    limit_memory();
    // Geçici dosya defteri: işçi çökerse ya da makine kapanırsa arkada kalan `.pathfinder-*.tmp`
    // dosyaları bir sonraki açılışta güvenle temizlenebilsin (bkz. `pf_convert::journal`).
    // Defter açılamazsa iş yine yapılır, yalnızca çökme sonrası temizlik kaydı tutulmaz.
    if let Some(d) = pf_store::data_dir() {
        let _ = pf_convert::journal::init(&journal_dir(&d));
    }
    let code = serve(std::io::stdin().lock(), std::io::stdout());
    pf_convert::journal::finish();
    Some(code)
}

/// İşçinin kullanabileceği bellek (bayt): bilgisayarınkinin dörtte üçü. Aşan ayırma başarısız olur ve
/// iş `memory` koduyla biter; sınırsız iş bütün bilgisayarı dondururdu. Bellek okunamazsa `None`.
#[cfg(any(target_os = "linux", windows))]
fn most_memory() -> Option<u64> {
    let total = crate::scan::memory_mb();
    (total > 0).then(|| (total * 3 / 4).max(LEAST_MEMORY_MB) << 20)
}

/// pf-ffmpeg'e de geçer; yalnız ekran kartını kullanan çağrıda kalkar (`pf_convert::video`), çünkü kart sürücüleri çok
/// yer ayırıp az kullanır.
/// Windows'ta sınır iş nesnesindedir ve yalnız gerçekten kullanılacak belleği saydığı için ona da geçer.
#[cfg(target_os = "linux")]
fn limit_memory() {
    use rustix::process::{getrlimit, setrlimit, Resource, Rlimit};
    let Some(most) = most_memory() else { return };
    let now = getrlimit(Resource::Data);
    let current = Some(now.current.map_or(most, |c| c.min(most)));
    let _ = setrlimit(Resource::Data, Rlimit { current, ..now });
}

/// Az bellekli bilgisayarda da işçiye bırakılan bellek (MB).
#[cfg(any(target_os = "linux", windows))]
const LEAST_MEMORY_MB: u64 = 3072;

/// Rust'ın, bellek ayrılamayınca süreci bitirmeden önce standart hataya yazdığı.
const NO_MEMORY: &[u8] = b"memory allocation of ";

/// Defterlerin durduğu dizin: veri dizininde `gecici/`.
fn journal_dir(data: &Path) -> PathBuf {
    data.join("gecici")
}

/// Sahibi ölmüş defterlerdeki geçici dosyaları siler: açılışta ve bir işçi öldürüldükten sonra.
/// Süren dönüşümlere (başka uygulama örnekleri dahil) ve deftere girmemiş dosyalara dokunmaz.
pub fn sweep_stale_temps(data: &Path) -> pf_convert::journal::Sweep {
    pf_convert::journal::sweep(&journal_dir(data))
}

fn serve(input: impl BufRead, out: impl Write + Send) -> i32 {
    let out = Mutex::new(out);
    let send = |m: &Msg| {
        let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = serde_json::to_writer(&mut *o, m);
        let _ = o.write_all(b"\n");
        let _ = o.flush();
    };
    let Some(Ok(line)) = input.lines().next() else {
        return 2;
    };
    let Ok(job) = serde_json::from_str::<Job>(&line) else {
        return 2;
    };

    #[cfg(debug_assertions)]
    let hook = std::env::var("PF_WORKER_TEST").unwrap_or_default();
    #[cfg(debug_assertions)]
    match hook.as_str() {
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(60));
        },
        "crash" => std::process::abort(),
        // Bilgisayarda olandan çok bellek ister; sayfaları kullanılmaz.
        "memory" => {
            let all = usize::try_from(crate::scan::memory_mb() << 20).unwrap_or(0);
            let most = (all / 8 * 7).max(usize::MAX >> 32);
            drop(std::hint::black_box(Vec::<u8>::with_capacity(most)));
        }
        _ => {}
    }

    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        send(&Msg::Progress(p));
        #[cfg(debug_assertions)]
        if hook == "hang_midway" && p > 0.3 {
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    };
    let dir_created = |d: &Path| send(&Msg::Dir(d.to_path_buf()));
    let ctl = pf_convert::Control {
        cancel: &cancel,
        progress: &progress,
        gpu_started: &|| send(&Msg::GpuStarted),
        gpu_waiting: &|| send(&Msg::GpuWaiting),
        dir_created: &dir_created,
    };
    match job {
        Job::GpuProbe => match pf_convert::probe_bundled_gpu() {
            Ok(gpu) => send(&Msg::Gpu(gpu)),
            Err(e) => {
                let e = pf_convert::ConvertError::from(e);
                send(&Msg::Failed(e.code().to_string()));
            }
        },
        Job::Convert {
            src,
            to,
            out_dir,
            hw_video,
            gpu,
            keep_metadata,
            openh264,
            when_busy,
        } => {
            // Bileşen yalnızca H.264'e çıkabilen hedeflerde yüklenir (resim, ses ve diğer video
            // işleri ona bakmaz; bozuk bir bileşen onları bozmaz). Doğrulanamazsa iş burada biter.
            let h264 = match openh264.filter(|_| may_encode_h264(to)) {
                Some(path) => match pf_convert::openh264::H264Codec::load(&path) {
                    Ok(c) => Some(std::sync::Arc::new(c)),
                    Err(e) => {
                        send(&Msg::Failed(e.code().to_string()));
                        return 0;
                    }
                },
                None => None,
            };
            let opts = pf_convert::Options {
                out_dir,
                keep_metadata,
                h264,
                when_busy: when_busy.unwrap_or_default(),
                ..pf_convert::Options::default()
            };
            match pf_convert::convert_with_gpu(
                &src,
                to,
                &opts,
                &ctl,
                hw_video.unwrap_or(HwVideo::Off),
                gpu.as_ref(),
            ) {
                Ok(o) => send(&Msg::Done {
                    files: o.files,
                    dir: o.dir,
                    notes: o.notes.into_iter().map(str::to_owned).collect(),
                }),
                Err(e) => send(&Msg::Failed(e.code().to_string())),
            }
        }
        Job::Compress {
            src,
            to,
            max_bytes,
            out_dir,
            budget_secs,
            keep_metadata,
        } => {
            let budget = Duration::from_secs(u64::from(budget_secs));
            match pf_convert::compress_with(
                &src,
                to,
                max_bytes,
                out_dir.as_deref(),
                budget,
                keep_metadata,
                &ctl,
            ) {
                Ok(o) => send(&Msg::Compressed(Compressed {
                    file: o.file,
                    before: o.before,
                    after: o.after,
                    method: o.method,
                })),
                Err(e) => send(&Msg::Failed(e.code().to_string())),
            }
        }
        Job::PdfInfo { src } => match pf_convert::pdf_pages::info(&src) {
            Ok(i) => send(&Msg::PdfInfo(i)),
            Err(e) => send(&Msg::Failed(e.code().to_string())),
        },
        Job::PdfThumbs { src, pages, side } => {
            let mut ready = |page, jpeg: Option<Vec<u8>>| {
                send(&Msg::Thumb {
                    page,
                    jpeg: jpeg.map(|j| base64(&j)),
                })
            };
            match pf_convert::pdf_pages::thumbnails(&src, &pages, side, &ctl, &mut ready) {
                Ok(()) => send(&Msg::Drawn),
                Err(e) => send(&Msg::Failed(e.code().to_string())),
            }
        }
        Job::PdfPages {
            sources,
            stamps,
            pages,
            mode,
            out_dir,
            keep_metadata,
        } => {
            let opts = pf_convert::Options {
                out_dir,
                keep_metadata,
                ..pf_convert::Options::default()
            };
            match pf_convert::pdf_pages::assemble(&sources, &stamps, &pages, mode, &opts, &ctl) {
                Ok(o) => send(&Msg::Done {
                    files: o.files,
                    dir: o.dir,
                    notes: o.notes.into_iter().map(str::to_owned).collect(),
                }),
                Err(e) => send(&Msg::Failed(e.code().to_string())),
            }
        }
        Job::Bench => {
            let ms = crate::scan::bench().as_millis();
            send(&Msg::Bench(u64::try_from(ms).unwrap_or(u64::MAX)));
        }
        Job::Ebook {
            src,
            out_dir,
            options,
        } => {
            let opts = pf_convert::Options {
                out_dir,
                ebook: Some(options),
                ..pf_convert::Options::default()
            };
            match pf_convert::convert(&src, Format::Epub, &opts, &ctl) {
                Ok(o) => send(&Msg::Done {
                    files: o.files,
                    dir: o.dir,
                    notes: o.notes.into_iter().map(str::to_owned).collect(),
                }),
                Err(e) => send(&Msg::Failed(e.code().to_string())),
            }
        }
        Job::EbookPreview { src } => match pf_convert::ebook_preview(&src) {
            Ok(p) => send(&Msg::EbookPreview(p)),
            Err(e) => send(&Msg::Failed(e.code().to_string())),
        },
        Job::EbookCover { src } => match pf_convert::ebook_cover(&src) {
            Ok(c) => send(&Msg::EbookCover(c)),
            Err(e) => send(&Msg::Failed(e.code().to_string())),
        },
    }
    0
}

/// İkili veri JSON satırında metin olarak taşınır.
fn base64(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = u32::from_be_bytes([0, c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)]);
        for i in 0..4 {
            let six = (n >> (18 - 6 * i)) as usize & 63;
            out.push(if i <= c.len() { SET[six] as char } else { '=' });
        }
    }
    out
}

// ---------------------------------------------------------------- ana süreç tarafı

/// Uygulamanın kendi ikilisiyle bir işi çalıştırır.
pub fn run(job: &Job, cancel: &AtomicBool, progress: &dyn Fn(f32)) -> Result<Reply, String> {
    let exe = std::env::current_exe().map_err(|_| "internal".to_string())?;
    let mut cmd = Command::new(exe);
    cmd.arg(FLAG);
    run_with(cmd, job, cancel, progress, IDLE_TIMEOUT)
}

/// Kartı işçide sınar. Sürücü yanıt vermezse ana süreci bekletmeden "kart yok" sayılır; donanım
/// yuvası doluysa ya da kilit açılamıyorsa kart bilinmiyor demektir (`Err`), sonuç saklanmaz.
pub fn gpu_probe() -> Result<Option<Gpu>, SlotError> {
    let Ok(exe) = std::env::current_exe() else {
        return Ok(None);
    };
    let mut cmd = Command::new(exe);
    cmd.arg(FLAG);
    gpu_probe_with(cmd)
}

pub fn gpu_probe_with(cmd: Command) -> Result<Option<Gpu>, SlotError> {
    match run_with(
        cmd,
        &Job::GpuProbe,
        &AtomicBool::new(false),
        &|_| {},
        Duration::from_secs(8),
    ) {
        Ok(Reply::Gpu(gpu)) => Ok(gpu),
        Err(code) if code == "gpuBusy" => Err(SlotError::Busy),
        Err(code) if code == "gpuLock" => Err(SlotError::Unavailable),
        _ => Ok(None),
    }
}

/// Bir dönüşümü işçide çalıştırır.
pub fn convert(
    src: &Path,
    to: Format,
    out_dir: Option<&Path>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
    hw: HwVideo,
    gpu: Option<&Gpu>,
) -> Result<Outcome, String> {
    convert_notifying(
        src,
        to,
        out_dir,
        cancel,
        progress,
        hw,
        gpu,
        false,
        None,
        WhenBusy::Wait,
        |_| {},
    )
}

/// Ekran kartı bildirimlerini de ileten dönüşüm (`gpu_queue.rs`).
#[allow(clippy::too_many_arguments)]
pub fn convert_notifying(
    src: &Path,
    to: Format,
    out_dir: Option<&Path>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
    hw: HwVideo,
    gpu: Option<&Gpu>,
    keep_metadata: bool,
    openh264: Option<&Path>,
    when_busy: WhenBusy,
    gpu_event: impl FnMut(GpuEvent),
) -> Result<Outcome, String> {
    let job = Job::Convert {
        hw_video: Some(hw),
        gpu: gpu.cloned(),
        src: src.to_path_buf(),
        to,
        out_dir: out_dir.map(Path::to_path_buf),
        keep_metadata,
        openh264: openh264.map(Path::to_path_buf),
        when_busy: Some(when_busy),
    };
    let mut cmd = Command::new(std::env::current_exe().map_err(|_| "internal")?);
    cmd.arg(FLAG);
    match run_with_gpu(cmd, &job, cancel, progress, IDLE_TIMEOUT, gpu_event)? {
        Reply::Converted(o) => Ok(o),
        _ => Err("internal".into()),
    }
}

/// Bir küçültmeyi işçide çalıştırır.
#[allow(clippy::too_many_arguments)]
pub fn compress(
    src: &Path,
    to: Option<Format>,
    max_bytes: u64,
    out_dir: Option<&Path>,
    budget_secs: u32,
    keep_metadata: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Compressed, String> {
    let job = Job::Compress {
        src: src.to_path_buf(),
        to,
        max_bytes,
        out_dir: out_dir.map(Path::to_path_buf),
        budget_secs,
        keep_metadata,
    };
    match run(&job, cancel, progress)? {
        Reply::Compressed(c) => Ok(c),
        _ => Err("internal".into()),
    }
}

/// Hız ölçümünü işçide çalıştırır; süre (ms) döner.
pub fn bench() -> Result<u64, String> {
    match run(&Job::Bench, &AtomicBool::new(false), &|_| {})? {
        Reply::Bench { ms } => Ok(ms),
        _ => Err("internal".into()),
    }
}

/// PDF'in sayfalarını okur.
pub fn pdf_info(src: &Path) -> Result<Info, String> {
    let job = Job::PdfInfo {
        src: src.to_path_buf(),
    };
    match run(&job, &AtomicBool::new(false), &|_| {})? {
        Reply::PdfInfo(i) => Ok(i),
        _ => Err("internal".into()),
    }
}

/// Sayfaların küçük resimlerini (base64 JPEG) hazır oldukça `ready`'ye verir.
pub fn pdf_thumbs(
    src: &Path,
    pages: Vec<u32>,
    side: u32,
    cancel: &AtomicBool,
    ready: impl FnMut(u32, Option<String>),
) -> Result<(), String> {
    let job = Job::PdfThumbs {
        src: src.to_path_buf(),
        pages,
        side,
    };
    let mut cmd = Command::new(std::env::current_exe().map_err(|_| "internal")?);
    cmd.arg(FLAG);
    match run_with_events(cmd, &job, cancel, &|_| {}, IDLE_TIMEOUT, |_| {}, ready)? {
        Reply::Drawn => Ok(()),
        _ => Err("internal".into()),
    }
}

/// Sayfaları kaydeder (`Job::PdfPages`).
pub fn pdf_pages(
    job: &Job,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Outcome, String> {
    match run(job, cancel, progress)? {
        Reply::Converted(o) => Ok(o),
        _ => Err("internal".into()),
    }
}

/// `cmd` işçiyi başlatan komuttur (testler ortam değişkeni ekleyebilsin diye dışarıdan gelir).
/// Hata durumunda arayüzün çevirdiği kısa kod döner: dönüştürücünün kendi kodları ya da
/// `cancelled`, `timeout`, `crashed`, `internal`.
pub fn run_with(
    cmd: Command,
    job: &Job,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
    idle_timeout: Duration,
) -> Result<Reply, String> {
    run_with_gpu(cmd, job, cancel, progress, idle_timeout, |_| {})
}

pub fn run_with_gpu(
    cmd: Command,
    job: &Job,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
    idle_timeout: Duration,
    gpu_event: impl FnMut(GpuEvent),
) -> Result<Reply, String> {
    run_with_events(
        cmd,
        job,
        cancel,
        progress,
        idle_timeout,
        gpu_event,
        |_, _| {},
    )
}

/// İşçinin standart hatasını kendimizinkine geçirir; işçi belleksiz kalıp ölüyorsa haber verir.
fn watch_memory(from: impl std::io::Read + Send + 'static) -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut from, mut line) = (BufReader::new(from), vec![]);
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let _ = std::io::stderr().write_all(&line);
            if line.starts_with(NO_MEMORY) {
                let _ = tx.send(());
            }
            line.clear();
        }
    });
    rx
}

pub fn run_with_events(
    mut cmd: Command,
    job: &Job,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
    idle_timeout: Duration,
    mut gpu_event: impl FnMut(GpuEvent),
    mut thumb: impl FnMut(u32, Option<String>),
) -> Result<Reply, String> {
    // İşçinin defteri nerede: komut başka bir veri dizini verdiyse (testler) o, yoksa uygulamanınki.
    let data_dir = cmd
        .get_envs()
        .find(|(k, _)| *k == "PF_DATA_DIR")
        .and_then(|(_, v)| v.map(PathBuf::from))
        .or_else(pf_store::data_dir);
    #[cfg(windows)]
    pf_convert::win::no_window(&mut cmd);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "internal".to_string())?;
    let pid = child.id();
    let starved = child.stderr.take().map(watch_memory);
    // İşçi işini standart girdiden okumadan hiçbir alt süreç başlatmaz: nesneye önce girer, sonra
    // başlattığı pf-ffmpeg de kendiliğinden içinde olur. Tanıtıcı bu işlevle (ya da uygulamayla)
    // kapanınca kalan süreçler biter.
    #[cfg(windows)]
    let tree = pf_convert::win::Job::adopt_limited(&child, most_memory()).ok();
    let mut guard = KillOnDrop(Some(&mut child));
    let child = guard.0.as_mut().expect("süreç var");

    let line = serde_json::to_string(job).map_err(|_| "internal".to_string())?;
    {
        let mut stdin = child.stdin.take().ok_or("internal")?;
        // İşçi daha okumadan ölmüşse yazma başarısız olur; sonuç aşağıda "crashed" çıkar.
        let _ = writeln!(stdin, "{line}");
    }

    let stdout = child.stdout.take().ok_or("internal")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Ok(m) = serde_json::from_str::<Msg>(&line) {
                if tx.send(m).is_err() {
                    break;
                }
            }
        }
    });

    let mut last = Instant::now();
    let mut stop_reason: Option<&'static str> = None;
    let result = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Msg::GpuStarted) => {
                last = Instant::now();
                gpu_event(GpuEvent::Started);
            }
            // Bekleyen işçi donmuş değildir: sessizlik süresi yeniden başlar. Beklemenin kendi
            // sınırı işçidedir (`pf_convert::GpuSlot::wait`).
            Ok(Msg::GpuWaiting) => {
                last = Instant::now();
                gpu_event(GpuEvent::Waiting);
            }
            Ok(Msg::Progress(p)) => {
                last = Instant::now();
                progress(p);
            }
            // Çok sayfalı çıktı klasörü açıldı: deftere girdiği için ayrıca izlenmez.
            Ok(Msg::Dir(_)) => last = Instant::now(),
            Ok(Msg::Done { files, dir, notes }) => {
                break Some(Ok(Reply::Converted(Outcome { files, dir, notes })))
            }
            Ok(Msg::Compressed(c)) => break Some(Ok(Reply::Compressed(c))),
            Ok(Msg::Gpu(gpu)) => break Some(Ok(Reply::Gpu(gpu))),
            Ok(Msg::Thumb { page, jpeg }) => {
                last = Instant::now();
                thumb(page, jpeg);
            }
            Ok(Msg::PdfInfo(i)) => break Some(Ok(Reply::PdfInfo(i))),
            Ok(Msg::Drawn) => break Some(Ok(Reply::Drawn)),
            Ok(Msg::Bench(ms)) => break Some(Ok(Reply::Bench { ms })),
            Ok(Msg::EbookPreview(p)) => break Some(Ok(Reply::EbookPreview(p))),
            Ok(Msg::EbookCover(c)) => break Some(Ok(Reply::EbookCover(c))),
            Ok(Msg::Failed(code)) => break Some(Err(code)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::Relaxed) {
                    stop_reason = Some("cancelled");
                } else if last.elapsed() > idle_timeout {
                    stop_reason = Some("timeout");
                }
                if stop_reason.is_some() {
                    let _ = child.kill();
                    break None;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break None,
        }
        // Her sayfada ileti gönderen iş hiç sessiz kalmaz: iptal yukarıdaki beklemeye bırakılmaz.
        if cancel.load(Ordering::Relaxed) {
            stop_reason = Some("cancelled");
            let _ = child.kill();
            break None;
        }
    };
    let _ = child.wait();
    guard.0 = None;
    // İleti işçi ölmeden yazılır; okuyan iş parçacığına kısa bir süre tanınır.
    if result.is_none() && stop_reason.is_none() {
        let told = starved.map(|s| s.recv_timeout(Duration::from_millis(500)));
        stop_reason = matches!(told, Some(Ok(()))).then_some("memory");
    }
    // İşçi öldürüldüyse pf-ffmpeg geçici dosyayı hâlâ açık tutabilir; aşağıdaki temizlikten önce biter.
    #[cfg(windows)]
    if let Some(tree) = &tree {
        tree.terminate();
    }

    match result {
        Some(r) => r,
        None => {
            // İşçi öldürüldü ya da çöktü: kilidi düşen defterindeki kayıtlı geçici dosyalar, yarım
            // sayfa klasörleri ve defterin kendisi temizlenir. Yalnızca ada bakılarak hiçbir şey
            // silinmez: deftere girmemiş (aidiyeti belirsiz) dosya kalır. Defter açılamamışsa
            // (veri dizini yok) arkada kalan geçici dosya da kalır.
            if let Some(d) = &data_dir {
                // Başka bir temizleyici (öteki uygulama örneği) o anda bu defteri işliyor olabilir: o
                // zaman kilitli görünür ve atlanır. Defter gidene dek kısa aralıklarla yeniden denenir;
                // böylece iptal ya da zaman aşımı bildirildiğinde işin artıkları temizlenmiş olur.
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    let _ = sweep_stale_temps(d);
                    if !pf_convert::journal::has_journal_of(&journal_dir(d), pid)
                        || Instant::now() >= deadline
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Err(stop_reason.unwrap_or("crashed").to_string())
        }
    }
}

/// Erken dönüşlerde (hata, panik) işçi arkada çalışır hâlde kalmasın.
struct KillOnDrop<'a>(Option<&'a mut Child>);

impl Drop for KillOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_metadata_is_sent_only_when_asked() {
        let job = |keep| Job::Convert {
            src: "/a/b.jpg".into(),
            to: Format::Png,
            out_dir: None,
            hw_video: None,
            when_busy: None,
            gpu: None,
            openh264: None,
            keep_metadata: keep,
        };
        let off = serde_json::to_string(&job(false)).unwrap();
        assert!(!off.contains("keep_metadata"), "{off}");
        let on = serde_json::to_string(&job(true)).unwrap();
        assert!(on.contains(r#""keep_metadata":true"#), "{on}");
        // Eski biçimdeki iş (alan yok) metadata'yı atar.
        let old: Job =
            serde_json::from_str(r#"{"op":"convert","src":"/a/b.jpg","to":"png"}"#).unwrap();
        assert!(matches!(
            old,
            Job::Convert {
                keep_metadata: false,
                ..
            }
        ));
        let c: Job = serde_json::from_str(
            r#"{"op":"compress","src":"/a/b.jpg","max_bytes":10,"budget_secs":1,"keep_metadata":true}"#,
        )
        .unwrap();
        assert!(matches!(
            c,
            Job::Compress {
                keep_metadata: true,
                ..
            }
        ));
    }

    #[test]
    fn openh264_path_is_sent_only_when_given() {
        let job = |p: Option<&str>| Job::Convert {
            src: "/a/b.webm".into(),
            to: Format::Mp4,
            out_dir: None,
            hw_video: None,
            when_busy: None,
            gpu: None,
            openh264: p.map(PathBuf::from),
            keep_metadata: false,
        };
        let off = serde_json::to_string(&job(None)).unwrap();
        assert!(!off.contains("openh264"), "{off}");
        let on = serde_json::to_string(&job(Some("/c/libopenh264.so"))).unwrap();
        assert!(on.contains(r#""openh264":"/c/libopenh264.so""#), "{on}");
        let back: Job = serde_json::from_str(&on).unwrap();
        assert!(
            matches!(back, Job::Convert { openh264: Some(p), .. } if p == Path::new("/c/libopenh264.so"))
        );
        // Eski biçimdeki iş: bileşen yok.
        let old: Job =
            serde_json::from_str(r#"{"op":"convert","src":"/a/b.webm","to":"mp4"}"#).unwrap();
        assert!(matches!(old, Job::Convert { openh264: None, .. }));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn serve_rejects_a_broken_openh264_before_converting() {
        // H.264'e çıkabilen hedefte (MP4/MOV/MKV) bileşen yolu bozuksa (yanlış dosya, yok) iş
        // `h264Broken` ile biter; dönüştürme hiç başlamaz, çıktı yazılmaz.
        let d = tempfile::tempdir().unwrap();
        let bogus = d.path().join("libopenh264.so");
        std::fs::write(&bogus, b"\x7fELF bozuk").unwrap();
        let video = d.path().join("klip.webm");
        std::fs::write(&video, b"bozuk video").unwrap();
        let job = |src: &Path, to, p: &Path| {
            serde_json::to_string(&Job::Convert {
                keep_metadata: false,
                hw_video: None,
                when_busy: None,
                gpu: None,
                openh264: Some(p.to_path_buf()),
                src: src.to_path_buf(),
                to,
                out_dir: None,
            })
            .unwrap()
        };
        for p in [
            bogus.clone(),
            d.path().join("yok.so"),
            d.path().to_path_buf(),
        ] {
            for to in [Format::Mp4, Format::Mov, Format::Mkv] {
                let msgs = serve_lines(job(&video, to, &p));
                assert!(
                    matches!(msgs.as_slice(), [Msg::Failed(c)] if c == "h264Broken"),
                    "{to:?}: {msgs:?}"
                );
            }
        }
        // H.264'e hiç çıkmayan hedefler bileşene bakmaz: bozuk bileşen resim işini bozmaz.
        let svg = d.path().join("a.svg");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#,
        )
        .unwrap();
        match serve_lines(job(&svg, Format::Png, &bogus)).last() {
            Some(Msg::Done { files, .. }) => assert_eq!(files[0], d.path().join("a.png")),
            other => panic!("{other:?}"),
        }
        let mut left: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["a.png", "a.svg", "klip.webm", "libopenh264.so"]);
    }

    #[test]
    fn serve_reports_progress_and_result() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.svg");
        std::fs::write(
            &src,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#,
        )
        .unwrap();
        let job = serde_json::to_string(&Job::Convert {
            keep_metadata: false,
            hw_video: None,
            when_busy: None,
            gpu: None,
            openh264: None,
            src,
            to: Format::Png,
            out_dir: None,
        })
        .unwrap();
        let mut out = Vec::new();
        assert_eq!(serve(std::io::Cursor::new(format!("{job}\n")), &mut out), 0);
        let msgs: Vec<Msg> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(matches!(msgs.first(), Some(Msg::Progress(_))));
        match msgs.last() {
            Some(Msg::Done {
                files, dir: None, ..
            }) => assert_eq!(files[0], d.path().join("a.png")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn serve_compresses_to_the_limit() {
        // Gürültülü bir JPEG: kalite düşürülmeden sınıra sığmaz.
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("foto.jpg");
        let mut seed = 7u32;
        let img = image::RgbImage::from_fn(900, 600, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let [a, b, c, _] = seed.to_le_bytes();
            image::Rgb([a, b, c])
        });
        img.save(&src).unwrap();
        let before = std::fs::metadata(&src).unwrap().len();
        let limit = before / 3;
        let job = serde_json::to_string(&Job::Compress {
            keep_metadata: false,
            src: src.clone(),
            to: None,
            max_bytes: limit,
            out_dir: None,
            budget_secs: 5,
        })
        .unwrap();
        let mut out = Vec::new();
        assert_eq!(serve(std::io::Cursor::new(job), &mut out), 0);
        let msgs: Vec<Msg> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        match msgs.last() {
            Some(Msg::Compressed(c)) => {
                assert_eq!(c.file, d.path().join("foto (1).jpg"));
                assert_eq!(c.before, before);
                assert!(c.after <= limit, "{} > {limit}", c.after);
                assert_eq!(std::fs::metadata(&c.file).unwrap().len(), c.after);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::metadata(&src).unwrap().len(), before);
    }

    #[test]
    fn serve_reports_failure_codes() {
        let job = serde_json::to_string(&Job::Convert {
            keep_metadata: false,
            hw_video: None,
            when_busy: None,
            gpu: None,
            openh264: None,
            src: "/yok/boyle/bir/dosya.png".into(),
            to: Format::Jpeg,
            out_dir: None,
        })
        .unwrap();
        let mut out = Vec::new();
        serve(std::io::Cursor::new(job), &mut out);
        assert_eq!(
            String::from_utf8(out).unwrap().trim(),
            r#"{"failed":"notFound"}"#
        );
    }

    fn serve_lines(input: String) -> Vec<Msg> {
        let mut out = Vec::new();
        assert_eq!(serve(std::io::Cursor::new(input), &mut out), 0);
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn job_json_carries_the_operation() {
        let job = Job::Convert {
            keep_metadata: false,
            hw_video: None,
            when_busy: None,
            gpu: None,
            openh264: None,
            src: "/a/b.png".into(),
            to: Format::Jpeg,
            out_dir: Some("/c".into()),
        };
        assert_eq!(
            serde_json::to_string(&job).unwrap(),
            r#"{"op":"convert","src":"/a/b.png","to":"jpeg","out_dir":"/c"}"#
        );
        assert_eq!(
            serde_json::to_string(&Job::Bench).unwrap(),
            r#"{"op":"bench"}"#
        );
        // Bilinmeyen iş reddedilir.
        assert_eq!(
            serve(std::io::Cursor::new(r#"{"op":"yok"}"#), Vec::new()),
            2
        );
    }

    #[test]
    fn serve_writes_into_out_dir() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("cikti");
        std::fs::create_dir(&out).unwrap();
        let src = d.path().join("a.svg");
        std::fs::write(
            &src,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#,
        )
        .unwrap();
        let job = serde_json::to_string(&Job::Convert {
            keep_metadata: false,
            hw_video: None,
            when_busy: None,
            gpu: None,
            openh264: None,
            src,
            to: Format::Png,
            out_dir: Some(out.clone()),
        })
        .unwrap();
        match serve_lines(job).last() {
            Some(Msg::Done {
                files, dir: None, ..
            }) => assert_eq!(files[..], [out.join("a.png")]),
            other => panic!("{other:?}"),
        }
        assert!(!d.path().join("a.png").exists());
    }

    #[test]
    fn serve_rejects_garbage_input() {
        assert_eq!(serve(std::io::Cursor::new("bozuk"), Vec::new()), 2);
        assert_eq!(serve(std::io::Cursor::new(""), Vec::new()), 2);
    }
}
