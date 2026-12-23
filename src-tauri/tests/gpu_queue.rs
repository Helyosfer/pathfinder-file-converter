//! GPU sırası (DSK-007): tek donanım yuvasını paylaşan gerçek işçi süreçleri. Gerçek GPU yoktur;
//! `pf-ffmpeg` yerine geçen bir test çifti `h264_nvenc` çağrısını taklit eder, çözümlemeyi gerçek
//! ffmpeg'e bırakır. Kilit dosyası, süreçler, defter ve geçici dosyalar gerçektir.
#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pathfinder_lib::worker::{gpu_probe_with, run_with_gpu, GpuEvent, Job, Reply, FLAG};
use pf_convert::SlotError;

/// `h264_nvenc` çağrısı: aynı anda ikinci bir çağrı varsa `cakisma` yazar; `git` dosyası gelene dek
/// ilerleme bildirerek sürer. `bozul` dosyası varsa gerçek bir donanım hatası gibi yarıda kalır.
const SHIM: &str = r#"#!/bin/sh
gpu=0
for arg do
  if [ "$arg" = h264_nvenc ]; then gpu=1; fi
  last=$arg
done
if [ "$gpu" = 0 ]; then exec "$PF_REAL" "$@"; fi
if [ "$last" = - ]; then last=/dev/null; fi
mkdir "$PF_CTL/etkin" 2>/dev/null || echo cakisma >> "$PF_CTL/gunluk"
echo basladi >> "$PF_CTL/gunluk"
printf 'yarim' > "${last#file:}"
n=1
while [ ! -e "$PF_CTL/git" ]; do
  printf 'frame=%s\nout_time_us=%s0000\nprogress=continue\n' "$n" "$n"
  n=$((n+1))
  sleep 0.05
done
rmdir "$PF_CTL/etkin" 2>/dev/null
if [ -e "$PF_CTL/bozul" ]; then echo 'OpenEncodeSessionEx failed' >&2; exit 1; fi
printf 'tam' > "${last#file:}"
printf 'frame=25\nout_time_us=1000000\nprogress=end\n'
"#;

struct Bench {
    root: tempfile::TempDir,
}

/// Hiçbir senaryo işçinin çalışma dizinine (testlerde depo ağacı olurdu) dosya bırakmamalı.
impl Drop for Bench {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_eq!(names(&self.path("bos")), [""; 0], "çalışma dizininde artık");
        }
    }
}

impl Bench {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for d in ["giris", "cikti", "veri", "calisma", "ctl", "bos"] {
            fs::create_dir(root.path().join(d)).unwrap();
        }
        let b = Bench { root };
        fs::write(b.path("pf-ffmpeg"), SHIM).unwrap();
        fs::set_permissions(b.path("pf-ffmpeg"), fs::Permissions::from_mode(0o700)).unwrap();
        b
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn touch(&self, name: &str) {
        fs::write(self.path("ctl").join(name), "").unwrap();
    }

    fn video(&self, name: &str) -> PathBuf {
        self.sized(name, "320x240")
    }

    fn sized(&self, name: &str, size: &str) -> PathBuf {
        let p = self.path("giris").join(name);
        assert!(Command::new(ffmpeg())
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("testsrc2=s={size}:d=1"))
            .args(["-c:v", "mpeg4"])
            .arg(&p)
            .status()
            .unwrap()
            .success());
        p
    }

    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_pathfinder"));
        c.arg(FLAG)
            .current_dir(self.path("bos"))
            .env("PF_DATA_DIR", self.path("veri"))
            .env("XDG_RUNTIME_DIR", self.path("calisma"))
            .env("PF_FFMPEG", self.path("pf-ffmpeg"))
            .env("PF_REAL", ffmpeg())
            .env("PF_CTL", self.path("ctl"))
            .env_remove("PF_WORKER_TEST");
        c
    }

    fn job(&self, src: &Path) -> Job {
        serde_json::from_value(serde_json::json!({
            "op": "convert", "src": src, "to": "mp4", "out_dir": self.path("cikti"),
            "hw_video": "on", "gpu": {"api": "nvenc", "name": "NVIDIA", "device": null}
        }))
        .unwrap()
    }

    fn job_with(&self, src: &Path, when_busy: &str, card: bool) -> Job {
        let mut j = serde_json::to_value(self.job(src)).unwrap();
        j["when_busy"] = when_busy.into();
        if !card {
            j["gpu"] = serde_json::Value::Null;
        }
        serde_json::from_value(j).unwrap()
    }

    fn started(&self) -> usize {
        self.log().iter().filter(|l| *l == "basladi").count()
    }

    fn log(&self) -> Vec<String> {
        fs::read_to_string(self.path("ctl/gunluk"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn outputs(&self) -> Vec<String> {
        names(&self.path("cikti"))
    }

    fn journals(&self) -> Vec<String> {
        let d = self.path("veri/gecici");
        if d.exists() {
            names(&d)
        } else {
            Vec::new()
        }
    }

    /// Kilidi tutulan (sahibi yaşayan) defterler.
    fn live_journals(&self) -> Vec<String> {
        let live = |n: &String| {
            fs::File::open(self.path("veri/gecici").join(n)).is_ok_and(|f| f.try_lock().is_err())
        };
        self.journals().into_iter().filter(live).collect()
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn ffmpeg() -> PathBuf {
    std::env::var_os("PF_FFMPEG")
        .map(PathBuf::from)
        .expect("PF_FFMPEG ayarlı değil: video testleri bir ffmpeg ister (scripts/check.sh)")
}

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "beklenen olmadı: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

type Ran = (Result<Reply, String>, Vec<GpuEvent>);

fn run_job(b: &Bench, cmd: Command, job: &Job, cancel: &AtomicBool, idle: Duration) -> Ran {
    let mut events = Vec::new();
    let r = run_with_gpu(cmd, job, cancel, &|_| {}, idle, |e| events.push(e));
    assert_eq!(b.journals(), b.live_journals(), "biten işin defteri kaldı");
    (r, events)
}

fn run(b: &Bench, src: &Path, cancel: &AtomicBool) -> Ran {
    run_job(b, b.command(), &b.job(src), cancel, IDLE)
}

const IDLE: Duration = Duration::from_secs(15);

fn done(r: &Ran) -> bool {
    matches!(r.0, Ok(Reply::Converted(_)))
        && r.1.iter().filter(|e| **e == GpuEvent::Started).count() == 1
        && r.1.last() == Some(&GpuEvent::Started)
}

/// Donanım yuvasını bu testin kendisi tutar: canlılık işareti vermeyen, donmuş bir sahip gibi.
fn hold_slot(b: &Bench) -> fs::File {
    let f = fs::File::create(b.path("calisma/pathfinder-h264.lock")).unwrap();
    f.try_lock().unwrap();
    f
}

fn is_waiting(events: &std::sync::Mutex<Vec<GpuEvent>>) -> bool {
    events.lock().unwrap().contains(&GpuEvent::Waiting)
}

/// Birinci süreç kilidi tutarken GPU'ya uygun ikinci süreç `needsH264` almaz; sırasını bekler ve
/// kilit bırakılınca işi tamamlar.
#[test]
fn second_process_waits_for_the_slot_instead_of_asking_for_h264() {
    let b = Bench::new();
    let (one, two) = (b.video("bir.mov"), b.video("iki.mov"));
    let never = AtomicBool::new(false);
    std::thread::scope(|s| {
        let first = s.spawn(|| run(&b, &one, &never));
        wait_until("ilk iş GPU'da", || b.started() == 1);
        let second = s.spawn(|| run(&b, &two, &never));
        // İkinci iş ya hemen (hatayla) biter ya da bekler; beklemesi için ona zaman tanı.
        let end = Instant::now() + Duration::from_millis(1500);
        while !second.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let early = second.is_finished();
        assert_eq!(b.started(), 1, "tek yuva: ikinci kodlama başlamamalı");
        // Beklerken kullanıcının klasöründe yalnızca süren ilk işin geçici dosyası var.
        assert_eq!(b.outputs().len(), 1, "{:?}", b.outputs());
        b.touch("git");
        let (first, second) = (first.join().unwrap(), second.join().unwrap());
        assert!(done(&first), "{first:?}");
        assert!(done(&second), "erken bitti: {early}, sonuç: {second:?}");
        assert!(!first.1.contains(&GpuEvent::Waiting), "{first:?}");
        assert!(second.1.contains(&GpuEvent::Waiting), "{second:?}");
    });
    assert_eq!(b.log(), ["basladi", "basladi"], "çakışma olmamalı");
    assert_eq!(b.outputs(), ["bir.mp4", "iki.mp4"]);
    assert_eq!(b.journals(), Vec::<String>::new());
}

/// Masaüstü ölçümünün (1, 2 ve 4 eşzamanlı iş) biçimi: hepsi biter, donanımda hiç çakışmaz.
#[test]
fn four_processes_finish_one_after_another() {
    let b = Bench::new();
    b.touch("git");
    let never = AtomicBool::new(false);
    let videos: Vec<_> = (1..=4).map(|i| b.video(&format!("v{i}.mov"))).collect();
    std::thread::scope(|s| {
        let jobs: Vec<_> = videos
            .iter()
            .map(|v| s.spawn(|| run(&b, v, &never)))
            .collect();
        for j in jobs {
            let r = j.join().unwrap();
            assert!(done(&r), "{r:?}");
        }
    });
    assert_eq!(b.log(), ["basladi"; 4], "çakışma olmamalı");
    assert_eq!(b.outputs(), ["v1.mp4", "v2.mp4", "v3.mp4", "v4.mp4"]);
    assert_eq!(b.journals(), Vec::<String>::new());
}

#[test]
fn a_waiting_process_can_be_cancelled_without_touching_the_holder() {
    let b = Bench::new();
    let (one, two) = (b.video("bir.mov"), b.video("iki.mov"));
    let (never, stop) = (AtomicBool::new(false), AtomicBool::new(false));
    let events = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        let first = s.spawn(|| run(&b, &one, &never));
        wait_until("ilk iş GPU'da", || b.started() == 1);
        let second = s.spawn(|| {
            run_with_gpu(b.command(), &b.job(&two), &stop, &|_| {}, IDLE, |e| {
                events.lock().unwrap().push(e)
            })
        });
        wait_until("ikinci iş bekliyor", || is_waiting(&events));
        let t = Instant::now();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(second.join().unwrap(), Err("cancelled".into()));
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert_eq!(b.outputs().len(), 1, "{:?}", b.outputs());
        b.touch("git");
        let first = first.join().unwrap();
        assert!(done(&first), "{first:?}");
    });
    assert!(!events.lock().unwrap().contains(&GpuEvent::Started));
    assert_eq!(b.log(), ["basladi"]);
    assert_eq!(b.outputs(), ["bir.mp4"]);
    assert_eq!(b.journals(), Vec::<String>::new());
}

/// Yuvayı tutan işçi öldürülürse (çökme) çekirdek kilidi bırakır; bekleyen iş sürer.
#[test]
fn a_killed_holder_frees_the_slot() {
    use std::io::Write;
    let b = Bench::new();
    let (one, two) = (b.video("bir.mov"), b.video("iki.mov"));
    let never = AtomicBool::new(false);
    let events = std::sync::Mutex::new(Vec::new());
    let mut holder = b
        .command()
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let line = serde_json::to_string(&b.job(&one)).unwrap();
    writeln!(holder.stdin.take().unwrap(), "{line}").unwrap();
    wait_until("ilk iş GPU'da", || b.started() == 1);
    std::thread::scope(|s| {
        let second = s.spawn(|| {
            run_with_gpu(b.command(), &b.job(&two), &never, &|_| {}, IDLE, |e| {
                events.lock().unwrap().push(e)
            })
        });
        wait_until("ikinci iş bekliyor", || is_waiting(&events));
        holder.kill().unwrap();
        holder.wait().unwrap();
        // Ölen işin sahte kodlayıcısı işaretini silemedi: ikinci kodlama çakışma sayılmasın.
        let _ = fs::remove_dir(b.path("ctl/etkin"));
        b.touch("git");
        let r = second.join().unwrap();
        assert!(matches!(r, Ok(Reply::Converted(_))), "{r:?}");
    });
    // Ölen işin yarım dosyası bir sonraki açılış temizliğinde gider.
    pathfinder_lib::worker::sweep_stale_temps(&b.path("veri"));
    assert_eq!(b.outputs(), ["iki.mp4"]);
    assert_eq!(b.journals(), Vec::<String>::new());
}

/// Bekleme, işçinin sessizlik sınırından uzun sürse de iş donmuş sayılmaz.
#[test]
fn waiting_longer_than_the_idle_limit_is_not_a_hang() {
    let b = Bench::new();
    b.touch("git");
    let src = b.video("bir.mov");
    let held = hold_slot(&b);
    let never = AtomicBool::new(false);
    let idle = Duration::from_millis(1800);
    std::thread::scope(|s| {
        let job = s.spawn(|| run_job(&b, b.command(), &b.job(&src), &never, idle));
        std::thread::sleep(Duration::from_secs(4));
        assert!(!job.is_finished(), "{:?}", job.join());
        drop(held);
        let r = job.join().unwrap();
        assert!(done(&r), "{r:?}");
    });
    assert_eq!(b.outputs(), ["bir.mp4"]);
}

/// İlerlemeyen bir sahip sonsuza kadar beklenmez; hata yine de H.264 bileşenini istemez.
#[test]
fn a_frozen_holder_ends_the_wait_with_its_own_code() {
    let b = Bench::new();
    let src = b.video("bir.mov");
    let _held = hold_slot(&b);
    let mut cmd = b.command();
    cmd.env("PF_GPU_STALL_MS", "500");
    let r = run_job(&b, cmd, &b.job(&src), &AtomicBool::new(false), IDLE);
    assert_eq!(r, (Err("gpuBusy".into()), vec![GpuEvent::Waiting]));
    assert_eq!(b.outputs(), Vec::<String>::new());
    assert_eq!(b.started(), 0);
}

/// Kilit dosyası oluşturulamıyorsa neden budur; bileşen eksikliği değil. Kilitsiz kodlanmaz.
#[test]
fn an_unwritable_lock_folder_has_its_own_code() {
    let b = Bench::new();
    let src = b.video("bir.mov");
    let dir = b.path("calisma");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    if fs::write(dir.join("deneme"), "").is_ok() {
        panic!("bu test root olarak çalıştırılamaz");
    }
    for when in ["wait", "report"] {
        let r = run_job(
            &b,
            b.command(),
            &b.job_with(&src, when, true),
            &AtomicBool::new(false),
            IDLE,
        );
        assert_eq!(r, (Err("gpuLock".into()), vec![]), "{when}");
    }
    assert_eq!(gpu_probe_with(b.command()), Err(SlotError::Unavailable));
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(b.outputs(), Vec::<String>::new());
    assert_eq!(b.started(), 0);
}

/// Sırası gelen işin gerçek donanım hatası eski sözleşmede kalır ve yuvayı bırakır.
#[test]
fn a_real_encoder_failure_after_waiting_keeps_the_old_contract() {
    let b = Bench::new();
    let (one, two) = (b.video("bir.mov"), b.video("iki.mov"));
    let never = AtomicBool::new(false);
    std::thread::scope(|s| {
        let first = s.spawn(|| run(&b, &one, &never));
        wait_until("ilk iş GPU'da", || b.started() == 1);
        let second = s.spawn(|| run(&b, &two, &never));
        std::thread::sleep(Duration::from_millis(300));
        b.touch("bozul");
        b.touch("git");
        for j in [first, second] {
            let r = j.join().unwrap();
            assert_eq!(r.0, Err("needsH264".into()));
            assert_eq!(r.1.last(), Some(&GpuEvent::Started));
        }
    });
    assert_eq!(b.log(), ["basladi", "basladi"], "iş başına tek deneme");
    assert_eq!(b.outputs(), Vec::<String>::new());
    fs::remove_file(b.path("ctl/bozul")).unwrap();
    let r = run(&b, &one, &never);
    assert!(done(&r), "{r:?}");
}

/// Uygulamanın kuyruğu: dolu yuvada işçi beklemeden döner; ekran kartı istemeyen işler etkilenmez.
#[test]
fn report_and_defer_return_at_once_and_spare_other_jobs() {
    let b = Bench::new();
    let src = b.video("bir.mov");
    let small = b.sized("kucuk.mov", "96x96");
    let never = AtomicBool::new(false);
    let go = |src: &Path, when: &str, card: bool| {
        run_job(&b, b.command(), &b.job_with(src, when, card), &never, IDLE)
    };
    let held = hold_slot(&b);
    let busy = (Err("gpuBusy".to_string()), vec![]);
    assert_eq!(go(&src, "report", true), busy);
    assert_eq!(go(&src, "defer", true), busy);
    drop(held);
    // Kart henüz sınanamadıysa (ilk açılışta yuva doluydu) uygun iş yine kuyruğa döner.
    assert_eq!(go(&src, "defer", false), busy);
    // GPU'ya uygun olmayan boyut: eski sözleşme.
    assert_eq!(go(&small, "defer", false).0, Err("needsH264".into()));
    // Akış kopyası (MPEG-4 → MKV) ne kart ne bileşen ister; kart doluyken de hemen biter.
    let _held = hold_slot(&b);
    let mut job = serde_json::to_value(b.job_with(&src, "defer", true)).unwrap();
    job["to"] = "mkv".into();
    let job: Job = serde_json::from_value(job).unwrap();
    let r = run_job(&b, b.command(), &job, &never, IDLE);
    assert!(
        matches!(r, (Ok(Reply::Converted(_)), ref e) if e.is_empty()),
        "{r:?}"
    );
    assert_eq!(b.outputs(), ["bir.mkv"]);
    assert_eq!(b.started(), 0);
}

/// İlk açılışta kartı başka bir uygulama örneği kullanıyorsa sonuç "kart yok" değil "bilinmiyor".
#[test]
fn probing_a_busy_card_is_not_a_missing_card() {
    let b = Bench::new();
    b.touch("git");
    let held = hold_slot(&b);
    assert_eq!(gpu_probe_with(b.command()), Err(SlotError::Busy));
    drop(held);
    let card = gpu_probe_with(b.command()).unwrap().expect("sahte NVENC");
    assert_eq!(card.api, pf_convert::GpuApi::Nvenc);
}

/// Otomatik eşik, ağır olmayan videoyu işlemciye bırakır. Bileşen yokken işlemci H.264 kodlayamaz:
/// çalışan kart varken indirme istenmez, iş kartta yapılır. Ayar Kapalı ise eski sözleşme sürer.
#[test]
fn automatic_uses_the_card_for_light_video_when_the_cpu_cannot_encode() {
    let b = Bench::new();
    b.touch("git");
    let src = b.video("kucuk.mov");
    let with_mode = |mode: &str| -> Job {
        let mut j = serde_json::to_value(b.job(&src)).unwrap();
        j["hw_video"] = mode.into();
        serde_json::from_value(j).unwrap()
    };
    let never = AtomicBool::new(false);
    let r = run_job(&b, b.command(), &with_mode("off"), &never, IDLE);
    assert_eq!(r, (Err("needsH264".into()), vec![]));
    let r = run_job(&b, b.command(), &with_mode("auto"), &never, IDLE);
    assert!(r.0.is_ok(), "{r:?}");
    assert_eq!(r.1, [GpuEvent::Started]);
    assert_eq!(b.outputs(), ["kucuk.mp4"]);
}
