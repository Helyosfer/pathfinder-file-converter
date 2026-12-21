//! Donanımın varlığını sürücü adıyla değil gerçek H.264 kodlamasıyla sınar.
use super::{args, ffmpeg, gop, h264_bitrate, opt, opts, Format, Job, Reporter, Stdout, Stream};
use crate::Control;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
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

// Dosyayı silmeyiz: silinirse ikinci süreç aynı adla başka bir inode açabilir.
// Kilit açık dosyaya aittir; işçi SIGKILL alsa bile çekirdek bırakır.
fn lock_in(dir: &Path) -> Option<File> {
    let mut open = File::options();
    open.create(true).read(true).write(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Linux x86_64: O_NOFOLLOW | O_NONBLOCK (geçici dizindeki bağ ve borular).
        open.mode(0o600).custom_flags(0o400000 | 0o4000);
    }
    let f = open.open(dir.join("pathfinder-h264.lock")).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    f.try_lock().ok()?;
    Some(f)
}
fn slot() -> Option<File> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    lock_in(&dir)
}

pub(super) fn acquire<'a>(
    hw: (HwVideo, Option<&'a Gpu>),
    to: Format,
    v: &Stream,
) -> Option<(&'a Gpu, File)> {
    if !matches!(to, Format::Mp4 | Format::Mov | Format::Mkv)
        || !eligible(hw.0, v.width, v.height, v.fps)
    {
        return None;
    }
    Some((hw.1?, slot()?))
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
        let format = if self.api == GpuApi::Nvenc {
            "format=yuv420p"
        } else {
            "format=nv12,hwupload"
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
                &[("c", "h264_vaapi"), ("rc_mode", "VBR"), ("quality", "1")],
            )),
            // FFmpeg bf=2 için en az 12 yüzey ayırır. 4K ve üstünde bf=1
            // sekiz yüzeye sığar ve 10 bit AV1 girişinde tepe RSS'yi düşürür.
            GpuApi::Nvenc => a.extend(opts(
                o,
                &[
                    ("c", "h264_nvenc"),
                    ("preset", "p5"),
                    ("rc", "vbr"),
                    ("cq", "26"),
                    ("surfaces", "8"),
                    ("bf", nvenc_b_frames(w, h)),
                ],
            )),
            GpuApi::Vulkan => a.extend(opts(
                o,
                &[("c", "h264_vulkan"), ("rc_mode", "cqp"), ("qp", "24")],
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
        };
        ffmpeg::run(bin, job, &Reporter::new(&ctl, 0.)).is_ok_and(|d| d.frames.unwrap_or(0) > 0)
    }
}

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

pub fn probe_bundled_gpu() -> Option<Gpu> {
    probe_gpu(&ffmpeg::locate().ok()?)
}

/// İşçi süreçte çağrılır. Sınama süresi sınırı ve sonuç önbelleği ana süreçtedir.
pub fn probe_gpu(bin: &Path) -> Option<Gpu> {
    let _slot = slot()?;
    let nv = Gpu {
        api: GpuApi::Nvenc,
        device: None,
        name: nvidia_name(),
    };
    if nv.works(bin) {
        return Some(nv);
    }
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
    #[test]
    fn exclusive() {
        let temp = tempfile::tempdir().unwrap();
        let held = lock_in(temp.path()).unwrap();
        assert!(lock_in(temp.path()).is_none());
        drop(held);
        assert!(lock_in(temp.path()).is_some());
    }
}
