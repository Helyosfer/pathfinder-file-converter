//! Donanımın varlığını sürücü adıyla değil gerçek H.264 kodlamasıyla sınar.
use super::{
    args, ffmpeg, gop, h264_bitrate, opt, opts, Format, Hw, Job, Reporter, Stdout, Stream,
};
use crate::{Control, ConvertError};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HwVideo {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuApi {
    Nvenc,
    Vaapi,
    Vulkan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gpu {
    pub api: GpuApi,
    pub device: Option<PathBuf>,
    pub name: String,
}

/// H.264 bileşeni olmayan iş, tek donanım yuvası doluyken ne yapar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WhenBusy {
    /// Yuvayı burada bekler.
    #[default]
    Wait,
    /// Beklemeden `GpuBusy` döner; çağıran işi kendi kuyruğuna alır.
    Report,
    /// GPU'ya uygun iş yuvaya hiç bakmadan `GpuBusy` döner: çağıranın kuyruğunda bekleyen var ya da
    /// kart henüz sınanamadı (o zaman kart bilgisi verilmeyebilir).
    Defer,
}

fn nvenc_b_frames(w: Option<u32>, h: Option<u32>) -> &'static str {
    if u64::from(w.unwrap_or_default()) * u64::from(h.unwrap_or_default()) >= 3840 * 2160 {
        "1"
    } else {
        "2"
    }
}

fn eligible(mode: HwVideo, width: Option<u32>, height: Option<u32>, fps: Option<f64>) -> bool {
    let (Some(w @ 128..=4096), Some(h @ 128..=4096)) = (width, height) else {
        return false;
    };
    match mode {
        HwVideo::Off => false,
        HwVideo::On => true,
        HwVideo::Auto => {
            w.max(h) >= 2560 || f64::from(w * h) * fps.unwrap_or_default() >= 1920. * 1080. * 50.
        }
    }
}

/// Tek donanım yuvası: bütün uygulama örnekleri ve işçiler aynı kilit dosyasını kullanır.
///
/// Dosya silinmez: silinirse ikinci süreç aynı adla başka bir inode açabilir. Kilit açık dosyaya
/// aittir; işçi SIGKILL alsa bile çekirdek bırakır.
#[derive(Debug)]
pub struct GpuSlot {
    file: File,
    beat: Mutex<Instant>,
}

/// Yuvanın alınamama nedeni.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotError {
    /// Başka bir iş tutuyor.
    Busy,
    /// Kilit dosyası açılamıyor ya da kilitlenemiyor (izin, eksik dizin, sıradan olmayan dosya).
    Unavailable,
    /// Beklerken iptal edildi.
    Cancelled,
}

impl From<SlotError> for ConvertError {
    fn from(e: SlotError) -> Self {
        match e {
            SlotError::Busy => ConvertError::GpuBusy,
            SlotError::Unavailable => ConvertError::GpuLock,
            SlotError::Cancelled => ConvertError::Cancelled,
        }
    }
}

const LOCK_NAME: &str = "pathfinder-h264.lock";
/// Beklerken kilide bakma aralığı.
const POLL: Duration = Duration::from_millis(100);
/// Yuva sahibinin canlılık işareti ve bekleyenin bildirimi en çok bu sıklıkta yazılır.
const BEAT: Duration = Duration::from_secs(1);
/// Yuvanın sahibi bu kadar süre hiç ilerlemezse beklemekten vazgeçilir. Uygulamanın kendi işçileri
/// 120 sn sessizlikte öldürülür; pay bundan büyük tutulur.
const STALL: Duration = Duration::from_secs(180);

fn stall_limit() -> Duration {
    // Yalnızca geliştirme derlemesinde (testler): sınır milisaniye olarak kısaltılabilir.
    #[cfg(debug_assertions)]
    if let Some(ms) = std::env::var("PF_GPU_STALL_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    STALL
}

/// Kart ilk kareyi bu sürede vermezse bırakılır, iş işlemciyle denenir. Sürücü sonsuz döngüye girebiliyor (AMD, Mesa
/// 26.2); uygulama sessiz işçiyi 120 sn'de öldürdüğü için pay ondan küçük tutulur.
const FIRST_FRAME: Duration = Duration::from_secs(45);

pub(super) fn first_frame_limit() -> Duration {
    // Yalnızca geliştirme derlemesinde (testler).
    #[cfg(debug_assertions)]
    if let Some(ms) = std::env::var("PF_GPU_FIRST_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    FIRST_FRAME
}

fn slot_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
}

fn open_lock(dir: &Path) -> Result<File, SlotError> {
    let mut open = File::options();
    open.create(true).read(true).write(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux x86_64: O_NOFOLLOW | O_NONBLOCK (geçici dizindeki bağ ve borular).
        open.mode(0o600).custom_flags(0o400000 | 0o4000);
    }
    match open.open(dir.join(LOCK_NAME)) {
        Ok(f) if f.metadata().is_ok_and(|m| m.is_file()) => Ok(f),
        _ => Err(SlotError::Unavailable),
    }
}

impl GpuSlot {
    /// Yuvayı beklemeden almayı dener.
    pub fn try_take() -> Result<GpuSlot, SlotError> {
        Self::lock(open_lock(&slot_dir())?).map_err(|(_, e)| e)
    }

    /// Yuva boşalana kadar bekler; bekledikçe `waiting` yaklaşık saniyede bir çağrılır. Sahibi
    /// [`STALL`] boyunca hiç ilerlemezse `Busy` döner (sonsuz bekleme yok).
    pub fn wait(cancel: &AtomicBool, waiting: &dyn Fn()) -> Result<GpuSlot, SlotError> {
        Self::wait_in(&slot_dir(), cancel, waiting, stall_limit())
    }

    fn lock(file: File) -> Result<GpuSlot, (File, SlotError)> {
        match file.try_lock() {
            Ok(()) => {
                let slot = GpuSlot {
                    file,
                    beat: Mutex::new(Instant::now()),
                };
                slot.touch();
                Ok(slot)
            }
            Err(fs::TryLockError::WouldBlock) => Err((file, SlotError::Busy)),
            Err(fs::TryLockError::Error(_)) => Err((file, SlotError::Unavailable)),
        }
    }

    fn wait_in(
        dir: &Path,
        cancel: &AtomicBool,
        waiting: &dyn Fn(),
        stall: Duration,
    ) -> Result<GpuSlot, SlotError> {
        let mut file = open_lock(dir)?;
        let sign = |f: &File| f.metadata().and_then(|m| m.modified()).ok();
        let mut seen = sign(&file);
        let mut alive = Instant::now();
        let mut told: Option<Instant> = None;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(SlotError::Cancelled);
            }
            file = match Self::lock(file) {
                Ok(slot) => return Ok(slot),
                Err((f, SlotError::Busy)) => f,
                Err((_, e)) => return Err(e),
            };
            // Saatler karşılaştırılmaz: yalnızca işaretin değişip değişmediğine bakılır.
            let now = sign(&file);
            if now != seen {
                seen = now;
                alive = Instant::now();
            } else if alive.elapsed() >= stall {
                return Err(SlotError::Busy);
            }
            if told.is_none_or(|t| t.elapsed() >= BEAT) {
                told = Some(Instant::now());
                waiting();
            }
            std::thread::sleep(POLL);
        }
    }

    /// Canlılık işareti: bekleyenler, ilerleyen işi donmuş sahipten bununla ayırır.
    pub(super) fn beat(&self) {
        let mut last = self.beat.lock().unwrap_or_else(|e| e.into_inner());
        if last.elapsed() >= BEAT {
            *last = Instant::now();
            self.touch();
        }
    }

    fn touch(&self) {
        let _ = self.file.set_modified(SystemTime::now());
    }
}

/// Bu iş (kart olsaydı) GPU'da denenir miydi: hedef, ayar ve boyut.
pub(super) fn wanted(mode: HwVideo, to: Format, v: &Stream) -> bool {
    matches!(to, Format::Mp4 | Format::Mov | Format::Mkv)
        && eligible(mode, v.width, v.height, v.fps)
}

/// Bu iş GPU'da denenebilir mi (kilit alınmadan). `false` ise yalnızca CPU yolu kalır.
pub(super) fn may_try(hw: Hw<'_>, to: Format, v: &Stream) -> bool {
    hw.gpu.is_some() && wanted(hw.mode, to, v)
}

impl Gpu {
    pub(super) fn init(&self) -> Option<Vec<OsString>> {
        match self.api {
            GpuApi::Nvenc => Some(vec![]),
            GpuApi::Vaapi => {
                let path = self.device.as_ref()?;
                let index = path.to_str()?.strip_prefix("/dev/dri/renderD")?;
                if index.is_empty() || !index.bytes().all(|x| x.is_ascii_digit()) {
                    return None;
                }
                Some(args(["-vaapi_device", path.to_str()?]))
            }
            // Aygıt sıra numarası açılışlar arasında değişebilir. Vulkan sürücüsüne
            // donanım adını zorla; llvmpipe ya da seçimsiz varsayılan aygıt yok.
            GpuApi::Vulkan => {
                let device = match self.name.as_str() {
                    "AMD" => "vulkan=vk:AMD",
                    "Intel" => "vulkan=vk:Intel",
                    "NVIDIA" => "vulkan=vk:NVIDIA",
                    _ => return None,
                };
                Some(args(["-init_hw_device", device, "-filter_hw_device", "vk"]))
            }
        }
    }

    pub(super) fn encoder(
        &self,
        o: usize,
        w: Option<u32>,
        h: Option<u32>,
        fps: Option<f64>,
        scale: &str,
    ) -> Vec<OsString> {
        let mut a = Vec::new();
        let format = match self.api {
            GpuApi::Nvenc => "format=yuv420p",
            // Renk örneğinin yeri ("sol", H.264'te zaten varsayılan) yazılınca saniyede 59,94 kareli 720p'nin başlığı
            // AMD sürücüsünü (Mesa 26.2) sonsuz döngüye sokuyor.
            GpuApi::Vaapi => "format=nv12,setparams=chroma_location=unspecified,hwupload",
            GpuApi::Vulkan => "format=nv12,hwupload",
        };
        a.extend(opt(o, "filter", format!("{scale},{format}")));
        a.extend(opt(o, "g", gop(fps).to_string()));
        a.extend(opt(o, "profile", "high"));
        if self.api != GpuApi::Vulkan {
            let bitrate = h264_bitrate(w, h, fps);
            a.extend(opt(o, "b", bitrate.to_string()));
            a.extend(opt(o, "maxrate", (bitrate * 3 / 2).to_string()));
            a.extend(opts(o, &[("qmin", "22"), ("qmax", "30")]));
        }
        match self.api {
            GpuApi::Vaapi => a.extend(opts(
                o,
                // `sei` listesinde olmayanlar: Amerikan yayınındaki gömülü altyazı (kodlayıcının başlık alanına
                // sığmayınca kodlama "yer kalmadı" hatasıyla duruyordu) ve kodlayıcının kimliği (işlemcinin adını ve
                // çekirdeğin sürümünü görüntünün içine yazıyordu).
                &[
                    ("c", "h264_vaapi"),
                    ("rc_mode", "VBR"),
                    ("quality", "1"),
                    ("sei", "timing+recovery_point"),
                ],
            )),
            // FFmpeg bf=2 için en az 12 yüzey ayırır. 4K ve üstünde bf=1
            // sekiz yüzeye sığar ve 10 bit AV1 girişinde tepe RSS'yi düşürür.
            GpuApi::Nvenc => a.extend(opts(
                o,
                &[
                    ("c", "h264_nvenc"),
                    // p5 ile kalite farkı en çok 0,14 VMAF; ekran kaydı gibi içerikte belirgin hızlı.
                    ("preset", "p4"),
                    ("rc", "vbr"),
                    ("cq", "26"),
                    ("surfaces", "8"),
                    ("bf", nvenc_b_frames(w, h)),
                ],
            )),
            GpuApi::Vulkan => a.extend(opts(
                o,
                &[
                    ("c", "h264_vulkan"),
                    ("rc_mode", "cqp"),
                    ("qp", "24"),
                    // Kendi varsayılanından yalnız kodlayıcının kimliği (işlemcinin ve sürücünün adı) eksiktir.
                    ("units", "aud+timing+recovery+a53_cc"),
                ],
            )),
        }
        a
    }
    fn works(&self, bin: &Path) -> bool {
        let Some(mut a) = self.init() else {
            return false;
        };
        a.extend(args(["-f", "lavfi", "-i", "testsrc2=s=256x144:d=0.2"]));
        a.extend(self.encoder(0, Some(256), Some(144), Some(25.), "scale=256:144"));
        a.extend(args(["-progress", "pipe:1", "-f", "null", "-"]));
        let cancel = AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        let job = Job {
            args: a,
            stdout: Stdout::Progress,
            stdin: None,
            range: (0., 1.),
            duration: Some(0.2),
            // Donanım kodlayıcısı: H.264 bileşeni gerekmez, geçmez.
            h264: None,
        };
        let rep = Reporter::new(&ctl, 0.).on_card(first_frame_limit());
        ffmpeg::run(bin, job, &rep).is_ok_and(|d| d.frames.unwrap_or(0) > 0)
    }
}

#[cfg(windows)]
fn nvidia_name() -> String {
    crate::win::adapters()
        .into_iter()
        .find(|n| n.contains("NVIDIA"))
        .unwrap_or_else(|| "NVIDIA".to_owned())
}

#[cfg(not(windows))]
fn nvidia_name() -> String {
    fs::read_dir("/proc/driver/nvidia/gpus")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .find_map(|entry| {
            fs::read_to_string(entry.path().join("information"))
                .ok()?
                .lines()
                .find_map(|line| Some(line.strip_prefix("Model:")?.trim().to_owned()))
        })
        .unwrap_or_else(|| "NVIDIA".to_owned())
}

pub fn probe_bundled_gpu() -> Result<Option<Gpu>, SlotError> {
    match ffmpeg::locate() {
        Ok(bin) => probe_gpu(&bin),
        Err(_) => Ok(None),
    }
}

/// İşçi süreçte çağrılır. Sınama süresi sınırı ve sonuç önbelleği ana süreçtedir.
///
/// Sınama da tek donanım yuvasını kullanır. Yuva doluyken ya da kilit açılamıyorken kartın olup
/// olmadığı bilinemez: `Err` döner, "kart yok" (`Ok(None)`) sayılmaz.
pub fn probe_gpu(bin: &Path) -> Result<Option<Gpu>, SlotError> {
    let _slot = GpuSlot::try_take()?;
    Ok(find_gpu(bin))
}

fn find_gpu(bin: &Path) -> Option<Gpu> {
    let nv = Gpu {
        api: GpuApi::Nvenc,
        device: None,
        name: nvidia_name(),
    };
    if nv.works(bin) {
        return Some(nv);
    }
    find_other(bin)
}

/// NVENC yoksa: Windows'ta kart adındaki üreticiye göre Vulkan (VAAPI yalnızca Linux'ta var).
#[cfg(windows)]
fn find_other(bin: &Path) -> Option<Gpu> {
    let names = crate::win::adapters();
    ["NVIDIA", "AMD", "Intel"].into_iter().find_map(|vendor| {
        names.iter().find(|n| n.contains(vendor))?;
        let card = Gpu {
            api: GpuApi::Vulkan,
            device: None,
            name: vendor.to_owned(),
        };
        card.works(bin).then_some(card)
    })
}

#[cfg(not(windows))]
fn find_other(bin: &Path) -> Option<Gpu> {
    let mut cards = Vec::new();
    for entry in fs::read_dir("/dev/dri").ok()?.flatten() {
        let node = entry.file_name();
        if !node.to_string_lossy().starts_with("renderD") {
            continue;
        }
        let pci = Path::new("/sys/class/drm").join(node).join("device");
        let attr = |key: &str| {
            fs::read_to_string(pci.join(key))
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let vendor = match attr("vendor").as_str() {
            "0x1002" => "AMD",
            "0x8086" => "Intel",
            "0x10de" => "NVIDIA",
            _ => "GPU",
        };
        let discrete = attr("mem_info_vram_total").parse::<u64>().unwrap_or(0)
            >= 2 * 1024 * 1024 * 1024
            || vendor == "NVIDIA";
        cards.push((!discrete, attr("boot_vga") != "1", entry.path(), vendor));
    }
    cards.sort();
    for api in [GpuApi::Vaapi, GpuApi::Vulkan] {
        for (_, _, path, vendor) in &cards {
            let card = Gpu {
                api,
                device: Some(path.clone()),
                name: (*vendor).to_owned(),
            };
            if card.works(bin) {
                return Some(card);
            }
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nvenc_surface_budget() {
        assert_eq!(nvenc_b_frames(Some(3840), Some(2160)), "1");
        assert_eq!(nvenc_b_frames(Some(2160), Some(3840)), "1");
        assert_eq!(nvenc_b_frames(Some(4096), Some(2160)), "1");
        assert_eq!(nvenc_b_frames(Some(3840), Some(2158)), "2");
        assert_eq!(nvenc_b_frames(Some(1920), Some(1080)), "2");
        assert_eq!(nvenc_b_frames(None, Some(2160)), "2");
    }
    #[test]
    fn thresholds() {
        use HwVideo::*;
        let ok = |mode, w, h, fps| eligible(mode, Some(w), Some(h), Some(fps));
        assert!(!ok(Off, 3840, 2160, 60.));
        assert!(!ok(Auto, 1920, 1080, 49.));
        assert!(ok(Auto, 1920, 1080, 50.));
        assert!(ok(Auto, 1080, 1920, 50.));
        assert!(!ok(Auto, 2559, 1440, 24.));
        assert!(ok(Auto, 2560, 1440, 24.));
        assert!(ok(Auto, 4096, 4096, 24.));
        assert!(!ok(On, 4097, 2160, 60.));
        assert!(!ok(On, 128, 127, 30.));
        assert!(ok(On, 128, 128, 30.));
        assert!(!eligible(Auto, Some(1920), Some(1080), None));
        assert!(eligible(Auto, Some(2560), Some(1440), None));
        assert!(!eligible(On, None, Some(720), None));
    }
    fn take(dir: &Path) -> Result<GpuSlot, SlotError> {
        GpuSlot::lock(open_lock(dir)?).map_err(|(_, e)| e)
    }

    #[test]
    fn exclusive() {
        let temp = tempfile::tempdir().unwrap();
        let held = take(temp.path()).unwrap();
        assert_eq!(take(temp.path()).unwrap_err(), SlotError::Busy);
        drop(held);
        // Aynı anda koşan başka bir test süreç açıyorsa, kilit tanıtıcısı `fork` ile `exec` arasında
        // o süreçte de bir an açık kalır; kilit ancak o kapanınca boşalır.
        let free = (0..200).any(|_| {
            take(temp.path()).is_ok() || {
                std::thread::sleep(std::time::Duration::from_millis(10));
                false
            }
        });
        assert!(free);
    }

    #[cfg(unix)]
    #[test]
    fn unusable_lock_is_not_reported_as_busy() {
        let temp = tempfile::tempdir().unwrap();
        let none = AtomicBool::new(false);
        let unavailable = |dir: &Path| {
            assert_eq!(take(dir).unwrap_err(), SlotError::Unavailable, "{dir:?}");
            let waited = GpuSlot::wait_in(dir, &none, &|| panic!("bekledi"), STALL);
            assert_eq!(waited.unwrap_err(), SlotError::Unavailable, "{dir:?}");
        };
        unavailable(&temp.path().join("yok"));
        // Kilit adında klasör ya da başka yere giden bağ.
        let folder = temp.path().join("klasor");
        fs::create_dir_all(folder.join(LOCK_NAME)).unwrap();
        unavailable(&folder);
        let link = temp.path().join("bag");
        fs::create_dir(&link).unwrap();
        std::os::unix::fs::symlink(temp.path().join("hedef"), link.join(LOCK_NAME)).unwrap();
        unavailable(&link);
        assert!(!temp.path().join("hedef").exists());
    }

    #[test]
    fn waiting_ends_when_the_holder_stops_making_progress() {
        let temp = tempfile::tempdir().unwrap();
        let _held = take(temp.path()).unwrap();
        let none = AtomicBool::new(false);
        let told = std::cell::Cell::new(0);
        let start = Instant::now();
        let r = GpuSlot::wait_in(
            temp.path(),
            &none,
            &|| told.set(told.get() + 1),
            Duration::from_millis(300),
        );
        assert_eq!(r.unwrap_err(), SlotError::Busy);
        assert!(start.elapsed() >= Duration::from_millis(300));
        assert_eq!(told.get(), 1);
    }

    #[test]
    fn a_living_holder_is_waited_for_beyond_the_stall_limit() {
        let temp = tempfile::tempdir().unwrap();
        let held = take(temp.path()).unwrap();
        let none = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(move || {
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(100));
                    held.touch();
                }
            });
            // Toplam bekleme (2 sn) sınırın (1 sn) iki katı; sahibi ilerledikçe sürer.
            let r = GpuSlot::wait_in(temp.path(), &none, &|| {}, Duration::from_secs(1));
            assert!(r.is_ok(), "{r:?}");
        });
    }

    #[test]
    fn waiting_can_be_cancelled() {
        let temp = tempfile::tempdir().unwrap();
        let _held = take(temp.path()).unwrap();
        let cancel = AtomicBool::new(false);
        let r = GpuSlot::wait_in(
            temp.path(),
            &cancel,
            &|| cancel.store(true, Ordering::Relaxed),
            STALL,
        );
        assert_eq!(r.unwrap_err(), SlotError::Cancelled);
    }
}
