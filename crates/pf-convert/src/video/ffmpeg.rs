//! ffmpeg'i bulma ve çalıştırma: ilerleme, iptal, ölüm bağı ve hata sınıflama.
//!
//! - ffmpeg yan ikilidir: uygulama ikilisinin yanında `pf-ffmpeg` (`pf-ffmpeg.exe`). Sistemdeki
//!   `ffmpeg`'e (PATH) asla başvurulmaz. Yalnızca hata ayıklama derlemelerinde ve testlerde
//!   `PF_FFMPEG` ortam değişkeni başka bir ikiliyi gösterebilir.
//! - Kullanıcının denetlediği hiçbir metin ffmpeg seçeneği olarak verilmez. Dosya yolları ayrı
//!   argümandır ve `file:` önekiyle verilir: `-` ile başlayan ad seçenek sanılmaz, `xyz:` ile
//!   başlayan ad başka bir protokol sanılmaz.
//! - ffmpeg'in standart hatası kullanıcıya gösterilmez; yalnızca hata kodunu seçmek için okunur.
//! - Linux'ta ffmpeg, onu başlatan iş parçacığı (dönüşümü yürüten iş parçacığı; ffmpeg
//!   bitene dek bekler) ölürse `SIGKILL` alır: işçi süreç öldürülünce ffmpeg arkada kalmaz.
//! - İsteğe bağlı H.264 bileşeninin mühürlü memfd'si (`crate::openh264`) yalnızca libopenh264
//!   kullanan çağrıya geçer (`Job::h264`): alt süreçte `FD_CLOEXEC` kaldırılır ve
//!   `PF_OPENH264_FD` verilir. Diğer bütün çağrılarda `PF_OPENH264_FD` ortamdan silinir; memfd
//!   `MFD_CLOEXEC` olduğundan onlara hiç geçmez.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use crate::openh264::H264Codec;
use crate::{Control, ConvertError};

#[cfg(windows)]
const BIN: &str = "pf-ffmpeg.exe";
#[cfg(not(windows))]
const BIN: &str = "pf-ffmpeg";

/// Standart hatadan saklanan en çok bayt (sonu tutulur; hata iletileri sondadır).
const STDERR_KEEP: usize = 64 * 1024;

/// `Stdout::Capture`'da toplanan en çok bayt (en büyüğü, PNG olarak alınan TIFF sayfası).
const CAPTURE_KEEP: u64 = 256 << 20;

/// ffmpeg'in yolu.
pub(crate) fn locate() -> Result<PathBuf, ConvertError> {
    #[cfg(debug_assertions)]
    if let Some(p) = std::env::var_os("PF_FFMPEG").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(p));
    }
    let exe = std::env::current_exe().map_err(|_| ConvertError::MissingComponent)?;
    let p = exe
        .parent()
        .ok_or(ConvertError::MissingComponent)?
        .join(BIN);
    if p.is_file() {
        Ok(p)
    } else {
        Err(ConvertError::MissingComponent)
    }
}

/// `file:` önekli, mutlak yol argümanı.
pub(crate) fn file_arg(p: &Path) -> Result<OsString, ConvertError> {
    let abs = std::path::absolute(p).map_err(|_| ConvertError::Read)?;
    let mut s = OsString::from("file:");
    s.push(abs.as_os_str());
    Ok(s)
}

/// Bir ffmpeg çağrısı.
pub(crate) struct Job<'a> {
    pub args: Vec<OsString>,
    /// Standart çıktı: `-progress pipe:1` satırları mı, yoksa toplanacak veri mi.
    pub stdout: Stdout,
    /// Standart girişe yazılacak veri (`-i pipe:0`); yoksa giriş kapalı.
    pub stdin: Option<&'a [u8]>,
    /// İlerleme aralığı: ffmpeg'in `out_time` / `duration` oranı bu aralığa yayılır.
    pub range: (f32, f32),
    /// Çıktının beklenen süresi (sn); bilinmiyorsa ilerleme `range.0`'da kalır.
    pub duration: Option<f64>,
    /// Bu çağrı libopenh264 ile kodluyorsa H.264 bileşeni; yalnızca o zaman alt sürece geçer.
    pub h264: Option<&'a H264Codec>,
}

/// Ara katmanın (`scripts/ffmpeg/openh264-shim`) bileşeni aradığı ortam değişkeni.
const FD_ENV: &str = "PF_OPENH264_FD";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stdout {
    Progress,
    Capture,
}

pub(crate) struct Done {
    /// `Stdout::Capture` ise standart çıktı.
    pub stdout: Vec<u8>,
    /// Son ilerleme bloğunun `out_time_us` değeri (µs).
    pub out_time_us: Option<i64>,
    /// Son ilerleme bloğundaki video karesi sayısı.
    pub frames: Option<i64>,
    /// Çözülemeyen altyazı satırı atlandı: ffmpeg bunu hata iletisiyle söyler ama başarıyla çıkar.
    pub subtitles_lost: bool,
    /// ffmpeg başarıyla çıktı ama hata da yazdı: kaynağın bir bölümünü okuyamamış olabilir.
    pub complained: bool,
}

/// Bir ilerleme bloğu (`-progress`), `progress=…` satırıyla biter.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Block {
    out_time_us: Option<i64>,
    total_size: Option<i64>,
    frame: Option<i64>,
}

/// İlerlemeyi tek yönlü tutan bildirici: hiçbir zaman geri gitmez.
pub(crate) struct Reporter<'a> {
    ctl: &'a Control<'a>,
    /// Son bildirilen değer (`f32` bitleri).
    last: AtomicU32,
    /// Ekran kartıyla kodlanan iş ([`Reporter::on_card`]).
    card: Option<Duration>,
}

impl<'a> Reporter<'a> {
    pub(crate) fn new(ctl: &'a Control<'a>, start: f32) -> Self {
        Reporter {
            ctl,
            last: AtomicU32::new(start.to_bits()),
            card: None,
        }
    }

    /// Bu bildiriciyle çalışan ffmpeg ekran kartını kullanır: ilk kareyi `limit` içinde yazmazsa durdurulur ve `Encode`
    /// döner. İşçinin bellek sınırı ona geçmez; kart sürücüleri çok yer ayırıp az kullanır.
    pub(crate) fn on_card(mut self, limit: Duration) -> Self {
        self.card = Some(limit);
        self
    }

    /// İptal bayrağı ve ilerleme (`probe` gibi bildirmeyen çağrılar için).
    pub(crate) fn control(&self) -> &Control<'a> {
        self.ctl
    }

    /// Son bildirilen ilerleme.
    pub(crate) fn last(&self) -> f32 {
        f32::from_bits(self.last.load(Ordering::Relaxed))
    }

    pub(crate) fn restart(&self) {
        self.last.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.report(0.0);
    }

    pub(crate) fn report(&self, p: f32) {
        let p = p
            .max(f32::from_bits(self.last.load(Ordering::Relaxed)))
            .min(1.0);
        self.last.store(p.to_bits(), Ordering::Relaxed);
        (self.ctl.progress)(p);
    }
}

/// ffmpeg'i çalıştırır, bitmesini bekler. İptal edilirse ffmpeg öldürülür ve `Cancelled` döner.
pub(crate) fn run(bin: &Path, job: Job<'_>, rep: &Reporter<'_>) -> Result<Done, ConvertError> {
    let ctl = rep.ctl;
    let mut cmd = Command::new(bin);
    cmd.args(base_args())
        .args(&job.args)
        .stdin(if job.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let keep = pass_h264(&mut cmd, job.h264);
    die_with_parent(&mut cmd, keep, rep.card.is_some());
    let child = cmd.spawn().map_err(|_| ConvertError::MissingComponent)?;
    #[cfg(windows)]
    let _tree = crate::win::Job::adopt(&child);
    let mut guard = KillOnDrop(Some(child));
    let child = guard.0.as_mut().expect("süreç var");

    if let (Some(data), Some(mut stdin)) = (job.stdin, child.stdin.take()) {
        // GIF paleti ya da TIFF. ffmpeg erken çıkarsa yazma hatası önemsizdir; sonucu çıkış kodu
        // söyler.
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
    }

    let stderr = child.stderr.take().ok_or(ConvertError::Encode)?;
    let err_thread = std::thread::spawn(move || read_tail(stderr));

    let stdout = child.stdout.take().ok_or(ConvertError::Encode)?;
    let (tx, rx) = mpsc::channel::<Event>();
    let mode = job.stdout;
    let out_thread = std::thread::spawn(move || match mode {
        Stdout::Progress => {
            let mut b = Block::default();
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                let num = || v.trim().parse::<i64>().ok();
                match k {
                    "out_time_us" => b.out_time_us = num(),
                    "total_size" => b.total_size = num(),
                    "frame" => b.frame = num(),
                    "progress" if tx.send(Event::Block(b.clone())).is_err() => break,
                    _ => {}
                }
            }
            Vec::new()
        }
        Stdout::Capture => {
            let mut v = Vec::new();
            let _ = stdout.take(CAPTURE_KEEP).read_to_end(&mut v);
            v
        }
    });

    let (lo, hi) = job.range;
    let mut last_block = Block::default();
    let started = std::time::Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Block(b)) => {
                // Yalnızca ffmpeg gerçekten ilerlediğinde bildirilir: donan bir ffmpeg'i
                // işçiyi izleyen süreç sessizlikten anlayıp durdurabilsin.
                if b != last_block {
                    let frac = match (b.out_time_us, job.duration) {
                        (Some(t), Some(d)) if d > 0.0 => {
                            ((t as f64 / 1e6) / d).clamp(0.0, 1.0) as f32
                        }
                        _ => 0.0,
                    };
                    rep.report(lo + (hi - lo) * frac);
                    last_block = b;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if ctl.cancel.load(Ordering::Relaxed) {
            break;
        }
        let late = rep.card.is_some_and(|l| started.elapsed() > l);
        if late && last_block.frame.unwrap_or(0) == 0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ConvertError::Encode);
        }
    }
    if ctl.cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ConvertError::Cancelled);
    }
    let status = child.wait().map_err(|_| ConvertError::Encode)?;
    guard.0 = None;
    let captured = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    #[cfg(debug_assertions)]
    if std::env::var_os("PF_FFMPEG_LOG").is_some() {
        // Yalnızca geliştirirken: ffmpeg'in komutu ve iletileri.
        eprintln!("ffmpeg {:?}\n{}", job.args, String::from_utf8_lossy(&err));
    }
    let err = String::from_utf8_lossy(&err);
    if !status.success() {
        return Err(classify_with(&err, job.h264.is_some()));
    }
    Ok(Done {
        stdout: captured,
        out_time_us: last_block.out_time_us,
        frames: last_block.frame,
        subtitles_lost: err.to_ascii_lowercase().contains("coding subtitles"),
        complained: !err.trim().is_empty(),
    })
}

/// Kaynağı okuyup akış dökümünü döner (`ffmpeg -i`). ffmpeg çıkış dosyası verilmediği için
/// her zaman hata koduyla çıkar; döküm standart hatadadır.
pub(crate) fn probe(
    bin: &Path,
    input: &[OsString],
    ctl: &Control<'_>,
) -> Result<String, ConvertError> {
    let mut cmd = Command::new(bin);
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "info"])
        .args(input)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let keep = pass_h264(&mut cmd, None);
    die_with_parent(&mut cmd, keep, false);
    let child = cmd.spawn().map_err(|_| ConvertError::MissingComponent)?;
    #[cfg(windows)]
    let _tree = crate::win::Job::adopt(&child);
    let mut guard = KillOnDrop(Some(child));
    let child = guard.0.as_mut().expect("süreç var");
    let stderr = child.stderr.take().ok_or(ConvertError::Decode)?;
    let err_thread = std::thread::spawn(move || read_tail(stderr));
    // Genellikle milisaniyeler sürer; yine de iptal beklemeden çalışsın.
    loop {
        if ctl.cancel.load(Ordering::Relaxed) {
            return Err(ConvertError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return Err(ConvertError::Decode),
        }
    }
    guard.0 = None;
    let err = err_thread.join().unwrap_or_default();
    Ok(String::from_utf8_lossy(&err).into_owned())
}

enum Event {
    Block(Block),
}

fn base_args() -> [&'static str; 6] {
    [
        "-hide_banner",
        "-nostdin",
        "-nostats",
        "-loglevel",
        "error",
        "-y",
    ]
}

fn read_tail(mut r: impl Read) -> Vec<u8> {
    let mut keep = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                keep.extend_from_slice(&buf[..n]);
                if keep.len() > 2 * STDERR_KEEP {
                    keep.drain(..keep.len() - STDERR_KEEP);
                }
            }
        }
    }
    keep
}

/// Bileşen verilen çağrıda ffmpeg'in libopenh264'ü açamaması (ara katman yükleyemedi ya da
/// kütüphane kodlayıcı oluşturamadı): bileşen bozuk. Bileşensiz çağrıda bu ileti beklenmez
/// (H.264 rotası ffmpeg'den önce `NeedsH264` verir); orada genel sınıflama geçerli.
fn classify_with(stderr: &str, h264_given: bool) -> ConvertError {
    let s = stderr.to_ascii_lowercase();
    if h264_given
        && (s.contains("pf-openh264:")
            || s.contains("libopenh264") && s.contains("unable to create encoder"))
    {
        return ConvertError::H264Broken;
    }
    classify(stderr)
}

/// ffmpeg'in hata dökümünden kullanıcıya gidecek kod.
pub(crate) fn classify(stderr: &str) -> ConvertError {
    let s = stderr.to_ascii_lowercase();
    if s.contains("no space left") || s.contains("disk quota") || s.contains("file too large") {
        ConvertError::NoSpace
    } else if s.contains("read-only file system") || s.contains("permission denied") {
        ConvertError::ReadOnly
    } else if s.contains("cannot allocate memory") {
        ConvertError::Memory
    } else if s.contains("dll mfplat.dll failed")
        || s.contains("could not find any mft")
        || s.contains("could not create mft")
    {
        ConvertError::NeedsMediaPack
    } else if s.contains("unknown encoder")
        || s.contains("encoder not found")
        || s.contains("no such filter")
        || s.contains("unrecognized option")
        || s.contains("option not found")
        || s.contains("unknown input format")
        || s.contains("requested output format") && s.contains("not known")
    {
        // Paketlenen ffmpeg'de beklenen bir parça (kodlayıcı, süzgeç, kodlayıcı seçeneği) yok.
        ConvertError::MissingComponent
    } else if s.contains("decoder not found")
        || s.contains("decoder (") && s.contains("not found")
        || s.contains("no decoder")
        || s.contains("unsupported codec")
        || s.contains("not supported in this build")
    {
        ConvertError::UnsupportedCodec
    } else {
        ConvertError::Decode
    }
}

/// Erken dönüşlerde (hata, panik) ffmpeg arkada çalışır hâlde kalmasın.
struct KillOnDrop(Option<Child>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Alt sürece geçecek bileşen tanıtıcısı: varsa `PF_OPENH264_FD` ayarlanır ve tanıtıcı numarası
/// döner (alt süreçte `FD_CLOEXEC`'i `die_with_parent` kaldırır); yoksa değişken ortamdan silinir
/// (dışarıdan gelen bir değer ffmpeg'e sızmasın).
#[cfg(target_os = "linux")]
fn pass_h264(cmd: &mut Command, h264: Option<&H264Codec>) -> Option<i32> {
    use std::os::fd::{AsFd, AsRawFd};
    match h264 {
        Some(c) => {
            let fd = c.as_fd().as_raw_fd();
            cmd.env(FD_ENV, fd.to_string());
            Some(fd)
        }
        None => {
            cmd.env_remove(FD_ENV);
            None
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn pass_h264(cmd: &mut Command, _h264: Option<&H264Codec>) -> Option<i32> {
    // Başka sistemlerde bileşen yüklenemez (`H264Codec::load`); değişken yine de geçmez.
    cmd.env_remove(FD_ENV);
    None
}

/// `keep`: alt süreçte açık kalacak (CLOEXEC'i kaldırılacak) tek tanıtıcı. `card`: ekran kartı kullanılacak.
#[cfg(target_os = "linux")]
fn die_with_parent(cmd: &mut Command, keep: Option<i32>, card: bool) {
    use std::os::unix::process::CommandExt;
    let parent = rustix::process::getpid();
    // SAFETY: `fork` ile `exec` arasında yalnızca sinyal-güvenli sistem çağrıları yapılır
    // (prctl, prlimit, getppid, fcntl); bellek ayrılmaz.
    unsafe {
        cmd.pre_exec(move || {
            rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL))?;
            // İşçinin bellek sınırı ekran kartı kullanan çağrıda kalkar.
            if card {
                let mut data = rustix::process::getrlimit(rustix::process::Resource::Data);
                data.current = data.maximum;
                rustix::process::setrlimit(rustix::process::Resource::Data, data)?;
            }
            // Üst süreç prctl'den önce ölmüşse sinyal hiç gelmez: hemen çık.
            if rustix::process::getppid() != Some(parent) {
                return Err(std::io::Error::from_raw_os_error(3)); // ESRCH
            }
            // Bileşen yalnızca bu çağrıya: tanıtıcı exec'ten sonra açık kalsın. Üst süreçte
            // tanıtıcı CLOEXEC kalır; değişiklik yalnızca bu alt sürecin kopyasına.
            if let Some(fd) = keep {
                if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

/// Windows'ta ölüm bağı iş nesnesidir (`win::Job`): başlatan süreç çökse de tanıtıcısı kapanır ve
/// ffmpeg biter. Burada yalnızca konsol penceresi açılması önlenir.
#[cfg(windows)]
fn die_with_parent(cmd: &mut Command, _keep: Option<i32>, _card: bool) {
    crate::win::no_window(cmd);
}

#[cfg(not(any(target_os = "linux", windows)))]
fn die_with_parent(_cmd: &mut Command, _keep: Option<i32>, _card: bool) {}

/// `OsStr` argüman listesi kurmak için kısaltma.
pub(crate) fn args<I, S>(it: I) -> Vec<OsString>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    it.into_iter().map(|s| s.as_ref().to_os_string()).collect()
}

/// Tek kareyi ayrı süreçte üretir. Diskte önizleme ya da kullanıcı metadata'sı tutulmaz.
pub fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    use pf_core::Format::*;
    if !path.is_file() {
        return None;
    }
    let demux = match pf_core::detect(path).ok()?.format {
        Mp4 | Mov | Avif | Heic => "mov",
        Mkv | Webm => "matroska",
        Avi => "avi",
        Ts => "mpegts",
        Gif => "gif",
        Png => "png_pipe",
        Jpeg => "jpeg_pipe",
        Webp => "webp_pipe",
        Bmp => "bmp_pipe",
        Tiff => "tiff_pipe",
        _ => return None,
    };
    let mut cmd = Command::new(locate().ok()?);
    cmd.args(base_args())
        .args([
            "-protocol_whitelist",
            "file",
            "-max_alloc",
            "134217728",
            "-threads",
            "1",
            "-max_pixels",
            "33554432",
            "-f",
            demux,
            "-i",
        ])
        .arg(file_arg(path).ok()?)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-filter_threads",
            "1",
            "-vf",
            "scale=96:64:force_original_aspect_ratio=increase,crop=96:64,setsar=1",
            "-threads",
            "1",
            "-map_metadata",
            "-1",
            "-c:v",
            "mjpeg",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let keep = pass_h264(&mut cmd, None);
    die_with_parent(&mut cmd, keep, false);
    let child = cmd.spawn().ok()?;
    #[cfg(windows)]
    let _tree = crate::win::Job::adopt(&child);
    let mut guard = KillOnDrop(Some(child));
    let child = guard.0.as_mut()?;
    let mut pipe = child.stdout.take()?.take(32769);
    let reader = std::thread::Builder::new()
        .spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes).ok()?;
            Some(bytes)
        })
        .ok()?;
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().ok()? {
            if !status.success() {
                return None;
            }
            let bytes = reader.join().ok()??;
            return (bytes.len() <= 32768
                && bytes.starts_with(&[255, 216])
                && bytes.ends_with(&[255, 217]))
            .then_some(bytes);
        }
        if start.elapsed() > Duration::from_secs(3) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_errors() {
        assert_eq!(
            classify("[out#0] Error opening output: No space left on device"),
            ConvertError::NoSpace
        );
        assert_eq!(
            classify("Error while filtering: Cannot allocate memory").code(),
            "memory"
        );
        assert_eq!(
            classify("Unknown encoder 'libopenh264'"),
            ConvertError::MissingComponent
        );
        assert_eq!(
            classify("Decoder (codec none) not found for input stream #0:0"),
            ConvertError::UnsupportedCodec
        );
        assert_eq!(
            classify("Invalid data found when processing input"),
            ConvertError::Decode
        );
    }

    /// Media Foundation'ı olmayan Windows ("N" sürümleri): dosya bozuk denmemeli.
    #[test]
    fn a_missing_windows_encoder_is_not_a_damaged_file() {
        for line in [
            "[h264_mf @ 0x1] DLL mfplat.dll failed to open",
            "[h264_mf @ 0x1] DLL mfplat.dll failed to find function MFTEnumEx",
            "[h264_mf @ 0x1] could not find any MFT for the given media type",
            "[h264_mf @ 0x1] could not create MFT",
        ] {
            let err = format!(
                "{line}\n[vost#0:0/h264_mf @ 0x2] Error while opening encoder\n\
                 [out#0/mp4 @ 0x3] Nothing was written into output file"
            );
            assert_eq!(classify(&err).code(), "needsMediaPack", "{line}");
        }
    }

    #[test]
    fn broken_component_is_reported_only_when_one_was_given() {
        let err = "pf-openh264: OpenH264 bileşeni yüklenemedi\n\
                   [libopenh264 @ 0x1] Unable to create encoder\n\
                   [vost#0:0/libopenh264 @ 0x2] Error while opening encoder";
        assert_eq!(classify_with(err, true), ConvertError::H264Broken);
        assert_eq!(classify_with(err, false), classify(err));
        assert_ne!(classify(err), ConvertError::H264Broken);
        // Bileşenle de olsa başka hatalar kendi kodunu korur.
        assert_eq!(
            classify_with("No space left on device", true),
            ConvertError::NoSpace
        );
    }

    /// Bileşenin dosya tanıtıcısı ve `PF_OPENH264_FD` yalnızca bileşen verilen çağrıya geçer;
    /// diğer çağrılar (çözümleme dahil) tanıtıcıyı görmez, ortam değişkenini de almaz.
    #[cfg(target_os = "linux")]
    #[test]
    fn component_fd_goes_only_to_the_call_that_needs_it() {
        use std::os::fd::{AsFd, AsRawFd};
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("ffmpeg");
        std::fs::write(
            &bin,
            r#"#!/bin/sh
for a do last=$a; done
m=-
for f in /proc/$$/fd/*; do
  case "$(readlink "$f")" in /memfd:pf-openh264*) m="${f##*/}" ;; esac
done
echo "env=${PF_OPENH264_FD-yok} memfd=$m" > "${last#file:}"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let codec = crate::openh264::H264Codec::for_test(b"deneme");
        let fd = codec.as_fd().as_raw_fd();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        let rep = Reporter::new(&ctl, 0.0);
        for give in [false, true] {
            let out = d.path().join(format!("{give}.txt"));
            run(
                &bin,
                Job {
                    args: vec![file_arg(&out).unwrap()],
                    stdout: Stdout::Progress,
                    stdin: None,
                    range: (0.0, 1.0),
                    duration: None,
                    h264: give.then_some(&codec),
                },
                &rep,
            )
            .unwrap();
            let want = if give {
                format!("env={fd} memfd={fd}\n")
            } else {
                "env=yok memfd=-\n".to_string()
            };
            assert_eq!(std::fs::read_to_string(&out).unwrap(), want);
        }
        // Çözümleme çağrısı bileşeni hiç görmez.
        let out = d.path().join("probe.txt");
        probe(&bin, &[file_arg(&out).unwrap()], &ctl).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "env=yok memfd=-\n");
    }

    #[test]
    fn file_arg_is_absolute_and_prefixed() {
        let a = file_arg(Path::new("-v.mp4")).unwrap();
        let s = a.to_string_lossy();
        let path = Path::new(s.strip_prefix("file:").unwrap());
        assert!(path.is_absolute(), "{s}");
        assert_eq!(path.file_name().unwrap(), "-v.mp4", "{s}");
    }
}
