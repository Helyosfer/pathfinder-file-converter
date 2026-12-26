//! İşçi süreç: gerçek uygulama ikilisi `--pf-worker` ile başlatılır. Donma ve çökme, yalnızca
//! hata ayıklama derlemesinde var olan `PF_WORKER_TEST` kancasıyla taklit edilir.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use pathfinder_lib::worker::GpuEvent;
use pathfinder_lib::worker::{run_with, Job, Outcome, Reply, FLAG};
use pf_core::Format;

/// Atlanan sınamayı standart hataya yazar ve `PF_SKIP_LEDGER` dizini verilmişse deftere kaydeder
/// (`scripts/test-skips.py` test adı sayarak özetler). Doğrudan yazılır (`eprintln!` değil): libtest başarılı
/// sınamaların `eprintln!` çıktısını yutar, atlama sessiz kalırdı. `tam`: testin gövdesi hiç çalışmadı;
/// `kismi`: test çalıştı ama adı geçen alt beklenti çalışmadı. Değişken verilmezse `PF_TEST_OPENH264`.
#[cfg(target_os = "linux")]
macro_rules! atlandi {
    (tam, $($t:tt)*) => { atlandi!(@ "PF_TEST_OPENH264", "tam", $($t)*) };
    (kismi, $($t:tt)*) => { atlandi!(@ "PF_TEST_OPENH264", "kismi", $($t)*) };
    (@ $var:expr, $kind:expr, $($t:tt)*) => {{
        use std::io::Write as _;
        let what = format!($($t)*);
        let test = std::thread::current()
            .name()
            .unwrap_or("?")
            .rsplit("::")
            .next()
            .unwrap_or("?")
            .to_string();
        let kind = if $kind == "tam" { "tam" } else { "kısmi" };
        let _ = writeln!(
            std::io::stderr(),
            "ATLANDI ({} yok, {kind}): {test}: {what}",
            $var
        );
        if let Some(dir) = std::env::var_os("PF_SKIP_LEDGER").filter(|d| !d.is_empty()) {
            let file = std::path::Path::new(&dir).join(format!("{}.tsv", std::process::id()));
            // Tek yazma çağrısı (O_APPEND): aynı süreçteki paralel testlerin satırları karışmaz.
            let line = format!("{}\t{}\t{test}\t{what}\n", $var, $kind);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
                let _ = f.write_all(line.as_bytes());
            }
        }
    }};
}

/// Testlerin ortak veri dizini: işçinin geçici dosya defteri gerçek
/// `~/.local/share/pathfinder`'a asla yazılmasın.
fn test_data_dir() -> &'static Path {
    static D: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    D.get_or_init(|| tempfile::tempdir().unwrap()).path()
}

fn cmd(hook: Option<&str>) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_pathfinder"));
    c.arg(FLAG);
    c.env("PF_DATA_DIR", test_data_dir());
    c.env_remove("PF_WORKER_TEST");
    if let Some(h) = hook {
        c.env("PF_WORKER_TEST", h);
    }
    c
}

fn conv(src: &Path, to: Format) -> Job {
    Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src: src.to_path_buf(),
        to,
        out_dir: None,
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

fn svg(dir: &Path) -> std::path::PathBuf {
    let p = dir.join("logo.svg");
    fs::write(&p, r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#0a0"/></svg>"##).unwrap();
    p
}

fn multi_page_pdf(pages: usize) -> Vec<u8> {
    use pdf_writer::{Content, Pdf, Rect, Ref};
    let mut pdf = Pdf::new();
    let (catalog, tree) = (Ref::new(1), Ref::new(2));
    let ids: Vec<Ref> = (0..pages).map(|i| Ref::new(10 + 2 * i as i32)).collect();
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(ids.iter().copied())
        .count(pages as i32);
    for id in &ids {
        let content = Ref::new(id.get() + 1);
        let mut page = pdf.page(*id);
        page.media_box(Rect::new(0.0, 0.0, 100.0, 50.0));
        page.parent(tree);
        page.contents(content);
        drop(page);
        let mut c = Content::new();
        c.rect(0.0, 0.0, 50.0, 50.0);
        c.fill_nonzero();
        pdf.stream(content, &c.finish());
    }
    pdf.finish()
}

/// Sayfaları 8×8 gri olan TIFF.
fn multi_page_tiff(pages: u32) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    for i in 0..pages {
        let data = b.len() as u32 + 2 + 9 * 12 + 4;
        let next = if i + 1 < pages { data + 64 } else { 0 };
        b.extend(9u16.to_le_bytes());
        for (tag, value) in [
            (256u16, 8),
            (257, 8),
            (258, 8),
            (259, 1),
            (262, 1),
            (273, data),
            (277, 1),
            (278, 8),
            (279, 64),
        ] {
            b.extend(tag.to_le_bytes());
            b.extend(4u16.to_le_bytes());
            b.extend(1u32.to_le_bytes());
            b.extend(value.to_le_bytes());
        }
        b.extend(next.to_le_bytes());
        b.extend([i as u8 * 40; 64]);
    }
    b
}

/// Çok sayfalı TIFF: PDF gibi klasöre çevrilir, küçültme kendi koduyla durur; yarıda donan işin ne
/// klasörü ne geçici PDF'i kalır.
#[test]
fn a_multi_page_tiff_behaves_like_a_pdf() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("faks.tif");
    fs::write(&src, multi_page_tiff(4)).unwrap();
    let run = |hook, job: &Job, patience| {
        let no = AtomicBool::new(false);
        run_with(
            cmd(hook),
            job,
            &no,
            &|_| {},
            Duration::from_millis(patience),
        )
    };
    for to in [Format::Png, Format::Pdf] {
        let r = run(Some("hang_midway"), &conv(&src, to), 800);
        assert_eq!(r, Err("timeout".to_string()));
        assert_eq!(names(d.path()), ["faks.tif"], "{to:?}");
    }
    let compress = Job::Compress {
        src: src.clone(),
        to: Some(Format::Jpeg),
        max_bytes: 100,
        out_dir: None,
        budget_secs: 1,
        keep_metadata: false,
    };
    assert_eq!(run(None, &compress, 20_000), Err("manyPages".to_string()));
    match run(None, &conv(&src, Format::Png), 20_000).unwrap() {
        Reply::Converted(Outcome { files, dir, notes }) => {
            assert_eq!((files.len(), notes.len()), (4, 0));
            assert_eq!(dir, Some(d.path().join("faks")));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn converts_in_a_separate_process() {
    let d = tempfile::tempdir().unwrap();
    let src = svg(d.path());
    let cancel = AtomicBool::new(false);
    let seen = std::cell::RefCell::new(Vec::new());
    let out = run_with(
        cmd(None),
        &conv(&src, Format::Png),
        &cancel,
        &|p| seen.borrow_mut().push(p),
        Duration::from_secs(30),
    )
    .unwrap();
    assert_eq!(
        out,
        Reply::Converted(Outcome {
            files: vec![d.path().join("logo.png")],
            dir: None,
            notes: vec![]
        })
    );
    assert_eq!(seen.borrow().last(), Some(&1.0));
}

#[test]
fn failure_codes_pass_through() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("bozuk.png");
    fs::write(&src, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRbozuk").unwrap();
    let cancel = AtomicBool::new(false);
    let r = run_with(
        cmd(None),
        &conv(&src, Format::Jpeg),
        &cancel,
        &|_| {},
        Duration::from_secs(30),
    );
    assert_eq!(r, Err("decode".to_string()));
}

#[test]
fn a_hung_worker_times_out_and_is_killed() {
    let d = tempfile::tempdir().unwrap();
    let src = svg(d.path());
    let cancel = AtomicBool::new(false);
    let t = Instant::now();
    let r = run_with(
        cmd(Some("hang")),
        &conv(&src, Format::Png),
        &cancel,
        &|_| {},
        Duration::from_millis(800),
    );
    assert_eq!(r, Err("timeout".to_string()));
    assert!(t.elapsed() < Duration::from_secs(10));
    assert_eq!(names(d.path()), ["logo.svg"]);
}

#[test]
fn cancel_kills_a_hung_worker_at_once() {
    let d = tempfile::tempdir().unwrap();
    let src = svg(d.path());
    let cancel = AtomicBool::new(false);
    let t = Instant::now();
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            cancel.store(true, Ordering::Relaxed);
        });
        let r = run_with(
            cmd(Some("hang")),
            &conv(&src, Format::Png),
            &cancel,
            &|_| {},
            Duration::from_secs(60),
        );
        assert_eq!(r, Err("cancelled".to_string()));
    });
    assert!(t.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_crashing_worker_is_reported() {
    let d = tempfile::tempdir().unwrap();
    let src = svg(d.path());
    let cancel = AtomicBool::new(false);
    let r = run_with(
        cmd(Some("crash")),
        &conv(&src, Format::Png),
        &cancel,
        &|_| {},
        Duration::from_secs(30),
    );
    assert_eq!(r, Err("crashed".to_string()));
    assert_eq!(names(d.path()), ["logo.svg"]);
}

/// Belleği tüketen iş bilgisayarı dondurmaz, ne olduğu söylenerek biter.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_worker_that_wants_too_much_memory_says_so() {
    let d = tempfile::tempdir().unwrap();
    let src = svg(d.path());
    let run = |hook| {
        run_with(
            cmd(hook),
            &conv(&src, Format::Png),
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_secs(30),
        )
    };
    assert_eq!(run(Some("memory")), Err("memory".to_string()));
    assert_eq!(names(d.path()), ["logo.svg"]);
    assert!(run(None).is_ok());
}

#[test]
fn half_written_page_folder_is_removed_after_a_hang() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("rapor.pdf");
    fs::write(&src, multi_page_pdf(4)).unwrap();
    let cancel = AtomicBool::new(false);
    let r = run_with(
        cmd(Some("hang_midway")),
        &conv(&src, Format::Png),
        &cancel,
        &|_| {},
        Duration::from_millis(800),
    );
    assert_eq!(r, Err("timeout".to_string()));
    assert_eq!(names(d.path()), ["rapor.pdf"]);
}

/// Yarım kalan sayfa klasörüne kullanıcı bir dosya koyduysa işçi öldürüldükten sonra yalnızca
/// bizim sayfalarımız silinir; klasör ve kullanıcının dosyası kalır (özyinelemeli silme yok).
#[test]
fn half_written_page_folder_keeps_a_users_file() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("rapor.pdf");
    fs::write(&src, multi_page_pdf(4)).unwrap();
    let placed = std::sync::Mutex::new(None);
    let r = run_with(
        cmd(Some("hang_midway")),
        &conv(&src, Format::Png),
        &AtomicBool::new(false),
        &|_| {
            let mut p = placed.lock().unwrap();
            if p.is_none() {
                let dir = fs::read_dir(d.path())
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .find(|p| p.is_dir());
                if let Some(dir) = dir {
                    fs::write(dir.join("notlarim.txt"), b"benim").unwrap();
                    *p = Some(dir);
                }
            }
        },
        // Yüklü bilgisayarda işçinin klasörü açması bir saniyeyi bulabilir.
        Duration::from_secs(4),
    );
    assert_eq!(r, Err("timeout".to_string()));
    let dir = placed
        .into_inner()
        .unwrap()
        .expect("sayfa klasörü görülmedi");
    assert_eq!(names(&dir), ["notlarim.txt"]);
    assert_eq!(fs::read(dir.join("notlarim.txt")).unwrap(), b"benim");
}

/// Kaynak ve kayıt yeri için iki ayrı klasör.
fn src_and_out() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let (src, out) = (d.path().join("kaynak"), d.path().join("cikti"));
    fs::create_dir(&src).unwrap();
    fs::create_dir(&out).unwrap();
    (d, src, out)
}

#[test]
fn output_goes_to_out_dir_and_never_overwrites() {
    let (_d, src_dir, out) = src_and_out();
    let src = svg(&src_dir);
    fs::write(out.join("logo.png"), b"eski").unwrap();
    let job = Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src: src.clone(),
        to: Format::Png,
        out_dir: Some(out.clone()),
    };
    let cancel = AtomicBool::new(false);
    let r = run_with(cmd(None), &job, &cancel, &|_| {}, Duration::from_secs(30)).unwrap();
    assert_eq!(
        r,
        Reply::Converted(Outcome {
            files: vec![out.join("logo (1).png")],
            dir: None,
            notes: vec![]
        })
    );
    assert_eq!(fs::read(out.join("logo.png")).unwrap(), b"eski");
    assert_eq!(names(&src_dir), ["logo.svg"]);
    assert_eq!(names(&out), ["logo (1).png", "logo.png"]);
}

#[test]
fn hang_in_out_dir_cleans_out_dir() {
    let (_d, src_dir, out) = src_and_out();
    let src = src_dir.join("rapor.pdf");
    fs::write(&src, multi_page_pdf(4)).unwrap();
    // Başka bir sürecin geçici dosyası dokunulmadan kalmalı.
    fs::write(out.join(".pathfinder-1-0.tmp"), b"x").unwrap();
    let job = Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src,
        to: Format::Png,
        out_dir: Some(out.clone()),
    };
    let cancel = AtomicBool::new(false);
    let r = run_with(
        cmd(Some("hang_midway")),
        &job,
        &cancel,
        &|_| {},
        Duration::from_millis(800),
    );
    assert_eq!(r, Err("timeout".to_string()));
    assert_eq!(names(&out), [".pathfinder-1-0.tmp"]);
    assert_eq!(names(&src_dir), ["rapor.pdf"]);
}

/// Video testlerinin ffmpeg'i (`PF_FFMPEG`; işçi süreç ortamdan devralır).
fn ffmpeg() -> std::path::PathBuf {
    let p = std::env::var_os("PF_FFMPEG")
        .filter(|p| !p.is_empty())
        .expect("PF_FFMPEG ayarlı değil: video testleri bir ffmpeg ister (scripts/check.sh)");
    std::path::PathBuf::from(p)
}

/// `lavfi` ile 20 sn'lik 640×360 MPEG-4 + AAC MOV (VP9'a kodlaması birkaç saniye sürer).
fn video(dir: &Path) -> std::path::PathBuf {
    let p = dir.join("klip.mov");
    let mut out = std::ffi::OsString::from("file:");
    out.push(&p);
    let o = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y"])
        // İptal testi kodlamanın ortasında iptal eder: WEBM (VP9 realtime) kodlaması birkaç ilerleme
        // olayı sürecek kadar uzun olmalı. 640×360 20 sn'lik kolay içerik 16 iş parçacığında
        // 0,5 sn'de bitip ara olay vermiyordu; 720p 60 sn + hafif gren ~2,3 sn (2 çekirdekte ~4 sn),
        // dosya ~18 MB.
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:r=30:d=60,noise=alls=6:allf=t+u",
        ])
        .args(["-f", "lavfi", "-i", "sine=f=440:duration=60"])
        .args(["-c:v", "mpeg4", "-q:v", "12", "-c:a", "aac", "-f", "mov"])
        .arg(out)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    p
}

/// Komut satırında `needle` geçen süreçler (ffmpeg arkada kaldı mı).
#[cfg(windows)]
fn processes_with(needle: &str) -> Vec<String> {
    const SCRIPT: &str = "Get-CimInstance Win32_Process -Filter \"Name='pf-ffmpeg.exe'\" | \
        Where-Object { $_.CommandLine -and $_.CommandLine.Contains($env:PF_NEEDLE) } | \
        ForEach-Object { $_.CommandLine }";
    let o = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("PF_NEEDLE", needle)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

#[cfg(not(windows))]
fn processes_with(needle: &str) -> Vec<String> {
    let mut v = Vec::new();
    for e in fs::read_dir("/proc").unwrap().flatten() {
        if let Ok(c) = fs::read(e.path().join("cmdline")) {
            let c = String::from_utf8_lossy(&c).replace('\0', " ");
            if c.contains(needle) {
                v.push(c);
            }
        }
    }
    v
}

/// Komut satırında `needle` geçen pf-ffmpeg'in kullanabileceği veri belleği (`None`: çalışmıyor).
#[cfg(target_os = "linux")]
fn data_limit(needle: &str) -> Option<String> {
    let read = |p: &Path| fs::read(p).map(|b| String::from_utf8_lossy(&b).replace('\0', " "));
    let limit = |dir: &Path| {
        let all = read(&dir.join("limits")).ok()?;
        let line = all.lines().find(|l| l.starts_with("Max data size"))?;
        line.split_whitespace().nth(3).map(str::to_owned)
    };
    fs::read_dir("/proc").unwrap().flatten().find_map(|e| {
        let line = read(&e.path().join("cmdline")).ok()?;
        let own = line.contains(needle) && line.split(' ').next()?.ends_with("pf-ffmpeg");
        own.then(|| limit(&e.path())).flatten()
    })
}

/// Windows'ta açık dosya silinemez: çöken işçinin ffmpeg'i de bitip geçici dosyayı bırakana kadar
/// beklenir (uygulamada temizlik zaten yeniden denenir). Bitmiyorsa ölüm bağı çalışmıyordur.
fn wait_closed(_dir: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let closed = || {
            temp_names(_dir).iter().all(|n| {
                let mut o = fs::File::options();
                o.read(true).share_mode(0).open(_dir.join(n)).is_ok()
            })
        };
        assert!(wait_for(closed, Duration::from_secs(5)), "ffmpeg yaşıyor");
    }
}

/// İptal edilen video dönüşümü: işçi öldürülür, ffmpeg onunla ölür, kayıt yerinde yarım
/// dosya kalmaz, kaynak değişmez.
#[test]
fn cancelled_video_kills_ffmpeg_and_leaves_nothing() {
    let (d, src_dir, out) = src_and_out();
    let src = video(&src_dir);
    let before = fs::read(&src).unwrap();
    let job = Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src: src.clone(),
        to: Format::Webm,
        out_dir: Some(out.clone()),
    };
    let cancel = AtomicBool::new(false);
    let seen = std::cell::RefCell::new(Vec::new());
    #[cfg(target_os = "linux")]
    let limit = std::cell::RefCell::new(None);
    let r = run_with(
        cmd(None),
        &job,
        &cancel,
        &|p| {
            seen.borrow_mut().push(p);
            #[cfg(target_os = "linux")]
            if limit.borrow().is_none() {
                *limit.borrow_mut() = data_limit(&d.path().to_string_lossy());
            }
            if p > 0.2 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
        Duration::from_secs(60),
    );
    assert_eq!(r, Err("cancelled".to_string()), "{:?}", seen.borrow());
    assert!(seen.borrow().iter().any(|p| *p > 0.2 && *p < 0.95));
    // İşçinin bellek sınırı işlemcide çalışan videoya da geçer: bozuk bir kayıt bilgisayarı dondurmasın.
    #[cfg(target_os = "linux")]
    {
        let limit = limit.into_inner().unwrap();
        assert!(limit.parse::<u64>().is_ok(), "{limit}");
    }
    // ffmpeg ölüm bağıyla ölür (sinyal eşzamansız: kısa bir süre tanınır).
    let needle = d.path().to_string_lossy().into_owned();
    let t = Instant::now();
    while !processes_with(&needle).is_empty() && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(processes_with(&needle), Vec::<String>::new());
    assert_eq!(names(&out), Vec::<String>::new());
    assert_eq!(names(&src_dir), ["klip.mov"]);
    assert_eq!(fs::read(&src).unwrap(), before);

    // Sonuna dek (MKV'ye akış kopyası, hızlı): çıktı kayıt yerinde, ilerleme 1'de biter.
    let job = Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src: src.clone(),
        to: Format::Mkv,
        out_dir: Some(out.clone()),
    };
    let cancel = AtomicBool::new(false);
    let last = std::cell::Cell::new(0.0f32);
    let r = run_with(
        cmd(None),
        &job,
        &cancel,
        &|p| last.set(p),
        Duration::from_secs(120),
    )
    .unwrap();
    assert_eq!(
        r,
        Reply::Converted(Outcome {
            files: vec![out.join("klip.mkv")],
            dir: None,
            notes: vec![]
        })
    );
    assert_eq!(last.get(), 1.0);
    assert_eq!(names(&src_dir), ["klip.mov"]);
}

#[test]
fn bench_runs_in_the_worker() {
    let cancel = AtomicBool::new(false);
    let r = run_with(
        cmd(None),
        &Job::Bench,
        &cancel,
        &|_| {},
        Duration::from_secs(60),
    );
    match r {
        Ok(Reply::Bench { ms }) => assert!(ms > 0 && ms < 60_000, "{ms}"),
        other => panic!("{other:?}"),
    }
}

/// Tek sayfalık "taranmış" PDF: sayfayı kaplayan gürültülü JPEG + görünmez metin.
fn scanned_pdf() -> Vec<u8> {
    use pdf_writer::{Content, Filter, Name, Pdf, Rect, Ref, Str};
    let mut seed = 11u32;
    let img = image::RgbImage::from_fn(900, 1200, |x, y| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let n = (seed >> 24) as u8 % 24;
        let ink = (y / 30) % 2 == 0 && (x / 12) % 3 != 0;
        let v = if ink { 40 + n } else { 220 + n };
        image::Rgb([v, v, v.saturating_sub(8)])
    });
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
        .encode_image(&img)
        .unwrap();
    let mut pdf = Pdf::new();
    let (catalog, tree, page, content, image, font) = (
        Ref::new(1),
        Ref::new(2),
        Ref::new(3),
        Ref::new(4),
        Ref::new(5),
        Ref::new(6),
    );
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree).kids([page]).count(1);
    let mut p = pdf.page(page);
    p.media_box(Rect::new(0.0, 0.0, 216.0, 288.0));
    p.parent(tree);
    p.contents(content);
    let mut res = p.resources();
    res.x_objects().pair(Name(b"Im0"), image);
    res.fonts().pair(Name(b"F1"), font);
    drop(res);
    drop(p);
    let mut x = pdf.image_xobject(image, &jpeg);
    x.filter(Filter::DctDecode);
    x.width(900);
    x.height(1200);
    x.color_space().device_rgb();
    x.bits_per_component(8);
    drop(x);
    pdf.type1_font(font).base_font(Name(b"Helvetica"));
    let mut c = Content::new();
    c.save_state();
    c.transform([216.0, 0.0, 0.0, 288.0, 0.0, 0.0]);
    c.x_object(Name(b"Im0"));
    c.restore_state();
    c.begin_text();
    c.set_font(Name(b"F1"), 10.0);
    c.set_text_rendering_mode(pdf_writer::types::TextRenderingMode::Invisible);
    c.next_line(20.0, 260.0);
    c.show(Str(b"taranmis sayfa"));
    c.end_text();
    pdf.stream(content, &c.finish());
    pdf.finish()
}

#[test]
fn compresses_a_scanned_pdf_in_the_worker() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("tarama.pdf");
    let bytes = scanned_pdf();
    fs::write(&src, &bytes).unwrap();
    let limit = bytes.len() as u64 / 2;
    let job = Job::Compress {
        keep_metadata: false,
        src: src.clone(),
        to: None,
        max_bytes: limit,
        out_dir: None,
        budget_secs: 5,
    };
    let cancel = AtomicBool::new(false);
    let r = run_with(cmd(None), &job, &cancel, &|_| {}, Duration::from_secs(60)).unwrap();
    let Reply::Compressed(c) = r else {
        panic!("{r:?}")
    };
    assert_eq!(c.file, d.path().join("tarama (1).pdf"));
    assert!(c.after <= limit, "{} > {limit}", c.after);
    assert_eq!(fs::metadata(&c.file).unwrap().len(), c.after);
    assert!(fs::read(&c.file).unwrap().starts_with(b"%PDF-"));
    assert_eq!(fs::read(&src).unwrap(), bytes);
    assert_eq!(names(d.path()), ["tarama (1).pdf", "tarama.pdf"]);
}

#[test]
fn gpu_probe_without_binary_returns_null() {
    let mut command = cmd(None);
    command.env("PF_FFMPEG", "/yok/pf-ffmpeg");
    let job: Job = serde_json::from_str(r#"{"op":"gpu_probe"}"#).unwrap();
    assert_eq!(
        run_with(
            command,
            &job,
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_secs(5)
        ),
        Ok(Reply::Gpu(None))
    );
}

#[test]
fn gpu_fields_are_optional_and_round_trip() {
    let legacy = serde_json::json!({"op":"convert","src":"a.mov","to":"mp4","out_dir":null});
    let job: Job = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(serde_json::to_value(job).unwrap(), legacy);
    let mut modern = legacy;
    modern["hw_video"] = serde_json::json!("on");
    modern["gpu"] = serde_json::json!({"api":"nvenc","name":"NVIDIA","device":null});
    let job: Job = serde_json::from_value(modern.clone()).unwrap();
    assert_eq!(serde_json::to_value(job).unwrap(), modern);
}

/// Testin Cisco OpenH264 ikilisi (`PF_TEST_OPENH264`); yoksa atlandığı yazılır.
#[cfg(target_os = "linux")]
fn openh264(test: &str) -> Option<std::path::PathBuf> {
    let p = std::env::var_os("PF_TEST_OPENH264").filter(|p| !p.is_empty());
    if p.is_none() {
        atlandi!(kismi, "{test}");
    }
    p.map(std::path::PathBuf::from)
}

/// Aynı program, argüman ve ortamla yeni bir komut.
#[cfg(target_os = "linux")]
fn clone_cmd(c: &Command) -> Command {
    let mut n = Command::new(c.get_program());
    n.args(c.get_args());
    for (k, v) in c.get_envs() {
        match v {
            Some(v) => n.env(k, v),
            None => n.env_remove(k),
        };
    }
    n
}

/// İşçide H.264 bileşeni: bileşensiz H.264 rotası `needsH264`, bozuk bileşen `h264Broken` verir
/// ve ikisi de arkada dosya bırakmaz; bileşenle (varsa) MP4 H.264 olarak yazılır. H.264
/// gerekmeyen video işi bileşensiz çalışır.
#[cfg(target_os = "linux")]
#[test]
fn h264_component_in_the_worker() {
    let (dir, input, output) = src_and_out();
    let src = input.join("klip.webm");
    assert!(Command::new(ffmpeg())
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x120:r=25:d=1",
            "-c:v",
            "libvpx-vp9",
            "-deadline",
            "realtime",
        ])
        .arg(&src)
        .status()
        .unwrap()
        .success());
    let original = fs::read(&src).unwrap();
    let job = |to: Format, openh264: Option<std::path::PathBuf>| Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264,
        src: src.clone(),
        to,
        out_dir: Some(output.clone()),
    };
    let go = |j: &Job| {
        run_with(
            cmd(None),
            j,
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_secs(60),
        )
    };
    assert_eq!(go(&job(Format::Mp4, None)), Err("needsH264".to_string()));
    assert_eq!(go(&job(Format::Mov, None)), Err("needsH264".to_string()));
    assert_eq!(names(&output), Vec::<String>::new());
    // Bozuk bileşen: yanlış içerik, var olmayan dosya, bağ.
    let bogus = dir.path().join("libopenh264-2.7.0-linux64.8.so");
    fs::copy("/bin/true", &bogus).unwrap();
    let link = dir.path().join("bag.so");
    std::os::unix::fs::symlink(&bogus, &link).unwrap();
    for p in [bogus, dir.path().join("yok.so"), link] {
        assert_eq!(
            go(&job(Format::Mp4, Some(p))),
            Err("h264Broken".to_string())
        );
    }
    assert_eq!(names(&output), Vec::<String>::new());
    // H.264 gerekmeyen hedef bileşensiz çalışır.
    match go(&job(Format::Mkv, None)).unwrap() {
        Reply::Converted(o) => assert_eq!(o.files, [output.join("klip.mkv")]),
        other => panic!("{other:?}"),
    }
    assert_eq!(fs::read(&src).unwrap(), original);
    let Some(p) = openh264("işçide bileşenle H.264 kodlaması") else {
        return;
    };
    match go(&job(Format::Mp4, Some(p))).unwrap() {
        Reply::Converted(o) => {
            assert_eq!(o.files, [output.join("klip.mp4")]);
            let probe = Command::new(ffmpeg())
                .args(["-hide_banner", "-i"])
                .arg(&o.files[0])
                .output()
                .unwrap();
            let dump = String::from_utf8_lossy(&probe.stderr);
            assert!(dump.contains("Video: h264 (High)"), "{dump}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(names(&output), ["klip.mkv", "klip.mp4"]);
    assert_eq!(fs::read(&src).unwrap(), original);
}

/// NVENC ilk kareleri yazdıktan sonra hata verirse ilerleme sıfırlanır.
/// Gerçek CPU kodlayıcısı yeni bir geçici dosyada işi tamamlamalı.
#[cfg(target_os = "linux")]
#[test]
fn gpu_midstream_failure_restarts_on_cpu() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, input, output) = src_and_out();
    let src = input.join("video.mov");
    assert!(Command::new(ffmpeg())
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=320x240:d=1",
            "-c:v",
            "mpeg4"
        ])
        .arg(&src)
        .status()
        .unwrap()
        .success());
    let original = fs::read(&src).unwrap();
    let shim = dir.path().join("pf-ffmpeg");
    fs::write(
        &shim,
        r#"#!/bin/sh
gpu=0
for arg do
  if [ "$arg" = h264_nvenc ]; then gpu=1; fi
  last=$arg
done
if [ "$gpu" = 1 ]; then
  printf 'partial' > "${last#file:}" || exit 2
  printf 'frame=18\nout_time_us=750000\nprogress=continue\n'
  exit 1
fi
exec "$PF_REAL" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o700)).unwrap();
    let mut command = cmd(None);
    command
        .env("PF_FFMPEG", shim)
        .env("PF_REAL", ffmpeg())
        .env("XDG_RUNTIME_DIR", dir.path());
    let mut json = serde_json::json!({
        "op":"convert","src":src,"to":"mp4","out_dir":output,
        "hw_video":"on","gpu":{"api":"nvenc","name":"NVIDIA","device":null}
    });
    // Bileşensiz: GPU yarıda kalınca CPU'ya dönülemez; `needsH264`, yarım dosya kalmaz.
    let job: Job = serde_json::from_value(json.clone()).unwrap();
    let mut started = 0;
    let r = pathfinder_lib::worker::run_with_gpu(
        clone_cmd(&command),
        &job,
        &AtomicBool::new(false),
        &|_| {},
        Duration::from_secs(15),
        |e| started += usize::from(e == GpuEvent::Started),
    );
    assert_eq!(r, Err("needsH264".to_string()));
    assert_eq!(started, 1);
    assert_eq!(names(&output), Vec::<String>::new());
    let Some(openh264) = openh264("GPU yarıda kalınca CPU'da (bileşenle) yeniden başlama")
    else {
        return;
    };
    json["openh264"] = serde_json::json!(openh264);
    let job: Job = serde_json::from_value(json).unwrap();
    let progress = std::cell::RefCell::new(Vec::new());
    let mut started = 0;
    let reply = pathfinder_lib::worker::run_with_gpu(
        command,
        &job,
        &AtomicBool::new(false),
        &|p| progress.borrow_mut().push(p),
        Duration::from_secs(15),
        |e| started += usize::from(e == GpuEvent::Started),
    )
    .unwrap();
    assert!(matches!(reply, Reply::Converted(_)));
    assert_eq!(started, 1);
    let p = progress.into_inner();
    assert!(p.windows(2).any(|w| w[0] > 0.6 && w[1] < 0.1), "{p:?}");
    assert_eq!(p.last(), Some(&1.0));
    assert_eq!(fs::read(src).unwrap(), original);
    assert_eq!(names(&output), ["video.mp4"]);
    assert!(fs::metadata(output.join("video.mp4")).unwrap().len() > 1000);
}

// ---------------------------------------------------------------- çökme sonrası temizlik

/// Bir dizindeki `.pathfinder-*.tmp` adları.
fn temp_names(dir: &Path) -> Vec<String> {
    names(dir)
        .into_iter()
        .filter(|n| n.starts_with(".pathfinder-") && n.ends_with(".tmp"))
        .collect()
}

/// Defter dizinindeki `.kayit` dosyaları.
fn journals(data: &Path) -> Vec<String> {
    let d = data.join("gecici");
    if !d.exists() {
        return Vec::new();
    }
    names(&d)
        .into_iter()
        .filter(|n| n.ends_with(".kayit"))
        .collect()
}

/// İşçiyi ana süreç olmadan başlatır (uygulama çökmüş gibi: ölünce kimse arkasını temizlemez).
fn bare_worker(data: &Path, job: &Job) -> std::process::Child {
    use std::io::Write;
    let mut c = Command::new(env!("CARGO_BIN_EXE_pathfinder"))
        .arg(FLAG)
        .env("PF_DATA_DIR", data)
        .env_remove("PF_WORKER_TEST")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = c.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::to_string(job).unwrap()).unwrap();
    c
}

fn wait_for(mut cond: impl FnMut() -> bool, limit: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < limit {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn webm_job(src: &Path, out: &Path) -> Job {
    Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src: src.to_path_buf(),
        to: Format::Webm,
        out_dir: Some(out.to_path_buf()),
    }
}

/// Başarılı iş ve normal iptal: defter kalmaz, kayıt yerinde geçici dosya kalmaz.
#[test]
fn journal_is_removed_after_success_and_after_cancel() {
    let data = tempfile::tempdir().unwrap();
    let (_d, src_dir, out) = src_and_out();
    let src = svg(&src_dir);
    let mut c = cmd(None);
    c.env("PF_DATA_DIR", data.path());
    let job = Job::Convert {
        keep_metadata: false,
        hw_video: None,
        gpu: None,
        when_busy: None,
        openh264: None,
        src,
        to: Format::Png,
        out_dir: Some(out.clone()),
    };
    let r = run_with(
        c,
        &job,
        &AtomicBool::new(false),
        &|_| {},
        Duration::from_secs(60),
    );
    assert!(matches!(r, Ok(Reply::Converted(_))), "{r:?}");
    assert_eq!(journals(data.path()), Vec::<String>::new());

    let vsrc = video(&src_dir);
    let cancel = AtomicBool::new(false);
    let mut c = cmd(None);
    c.env("PF_DATA_DIR", data.path());
    let r = run_with(
        c,
        &webm_job(&vsrc, &out),
        &cancel,
        &|p| {
            if p > 0.2 {
                cancel.store(true, Ordering::Relaxed)
            }
        },
        Duration::from_secs(60),
    );
    assert_eq!(r, Err("cancelled".to_string()));
    assert_eq!(temp_names(&out), Vec::<String>::new());
    assert_eq!(journals(data.path()), Vec::<String>::new());
}

/// Uygulama çöktü (işçi ana süreç olmadan öldü) ya da elektrik kesildi: geçici dosya ve defter
/// kalır; bir sonraki açılıştaki temizlik yalnızca o dosyayı siler, kullanıcının dosyalarına
/// (adı benzeyenler dahil) dokunmaz. Temizlik ikinci kez çalışınca bir şey yapmaz.
#[test]
fn crash_leftovers_are_removed_on_next_start_and_nothing_else() {
    let data = tempfile::tempdir().unwrap();
    let (_d, src_dir, out) = src_and_out();
    let src = video(&src_dir);
    let before = fs::read(&src).unwrap();
    // Kullanıcının dosyaları: biri geçici dosya adına benziyor ama bu uygulamanın değil.
    fs::write(out.join("tatil.mp4"), b"kullanici").unwrap();
    fs::write(out.join(".pathfinder-1-0.tmp"), b"baskasinin").unwrap();

    let mut w = bare_worker(data.path(), &webm_job(&src, &out));
    let wpid = w.id();
    assert!(wait_for(
        || temp_names(&out)
            .iter()
            .any(|n| n.starts_with(&format!(".pathfinder-{wpid}-"))),
        Duration::from_secs(30)
    ));
    // Çökme: SIGKILL (arkasını kimse temizlemez).
    w.kill().unwrap();
    w.wait().unwrap();
    wait_closed(&out);
    let left: Vec<String> = temp_names(&out)
        .into_iter()
        .filter(|n| n.starts_with(&format!(".pathfinder-{wpid}-")))
        .collect();
    assert!(!left.is_empty(), "çökmeden sonra geçici dosya kalmalıydı");
    assert_eq!(journals(data.path()).len(), 1);

    // Yeniden açılış.
    let s = pathfinder_lib::worker::sweep_stale_temps(data.path());
    assert_eq!(s.removed.len(), left.len(), "{s:?}");
    assert_eq!(temp_names(&out), [".pathfinder-1-0.tmp"]);
    assert_eq!(fs::read(out.join("tatil.mp4")).unwrap(), b"kullanici");
    assert_eq!(
        fs::read(out.join(".pathfinder-1-0.tmp")).unwrap(),
        b"baskasinin"
    );
    assert_eq!(journals(data.path()), Vec::<String>::new());
    assert_eq!(fs::read(&src).unwrap(), before);
    // İkinci açılış: yapacak bir şey yok.
    assert_eq!(
        pathfinder_lib::worker::sweep_stale_temps(data.path())
            .removed
            .len(),
        0
    );
}

/// Aynı anda çalışan ikinci bir uygulama örneği açılışta temizlik yapar: süren dönüşümün geçici
/// dosyasına dokunmaz, dönüşüm sonuna dek başarılı biter.
#[test]
fn a_second_instance_never_touches_a_running_conversion() {
    let data = tempfile::tempdir().unwrap();
    let (_d, src_dir, out) = src_and_out();
    let src = video(&src_dir);
    let job = webm_job(&src, &out);
    let mut c = cmd(None);
    c.env("PF_DATA_DIR", data.path());
    let sweeps = std::sync::Mutex::new(Vec::new());
    let r = run_with(
        c,
        &job,
        &AtomicBool::new(false),
        &|_| {
            let mut v = sweeps.lock().unwrap();
            if v.len() < 5 && !temp_names(&out).is_empty() {
                v.push(pathfinder_lib::worker::sweep_stale_temps(data.path()));
            }
        },
        Duration::from_secs(120),
    );
    assert!(matches!(r, Ok(Reply::Converted(_))), "{r:?}");
    let v = sweeps.into_inner().unwrap();
    assert!(!v.is_empty(), "dönüşüm sürerken temizlik denenmeliydi");
    for s in &v {
        assert!(s.removed.is_empty(), "{s:?}");
        assert!(s.live >= 1, "{s:?}");
    }
    assert_eq!(names(&out), ["klip.webm"]);
    assert_eq!(journals(data.path()), Vec::<String>::new());
}

/// İşçi öldürülünce yalnızca defterde kayıtlı geçici dosyaları silinir: aynı `.pathfinder-<pid>-`
/// önekini taşıyan ama deftere girmemiş bir dosya (aidiyeti belirsiz) kalır.
#[test]
fn killed_worker_cleanup_removes_only_recorded_files() {
    let data = tempfile::tempdir().unwrap();
    let (_d, src_dir, out) = src_and_out();
    let src = video(&src_dir);
    let job = webm_job(&src, &out);
    let mut c = cmd(Some("hang_midway"));
    c.env("PF_DATA_DIR", data.path());
    let decoy = std::sync::Mutex::new(None);
    let r = run_with(
        c,
        &job,
        &AtomicBool::new(false),
        &|_| {
            let mut d = decoy.lock().unwrap();
            if d.is_none() {
                if let Some(t) = temp_names(&out).first() {
                    // `.pathfinder-<pid>-<n>.tmp` → aynı pid'le kayıtsız bir dosya.
                    let pid = t.split('-').nth(1).unwrap().to_string();
                    let p = out.join(format!(".pathfinder-{pid}-999.tmp"));
                    fs::write(&p, b"kullanicinin").unwrap();
                    *d = Some(p);
                }
            }
        },
        // Yanında çekirdekleri dolduran testler varken ffmpeg'in ilk iletisi 1,5 sn'yi aşabiliyor.
        Duration::from_secs(4),
    );
    assert_eq!(r, Err("timeout".to_string()));
    let decoy = decoy.into_inner().unwrap().expect("geçici dosya görülmedi");
    assert_eq!(
        temp_names(&out),
        [decoy.file_name().unwrap().to_string_lossy().into_owned()],
        "kayıtlı geçici dosya silinmeli, kayıtsız olan kalmalı"
    );
    assert_eq!(fs::read(&decoy).unwrap(), b"kullanicinin");
    assert_eq!(names(&src_dir), ["klip.mov"]);
    assert_eq!(journals(data.path()), Vec::<String>::new());
}

/// İki ayrı gerçek işçi süreci aynı veri dizininde: biri dönüştürürken öteki çöker. Üçüncü bir
/// süreçten (bu test) yapılan temizlik çökenin geçici dosyalarını siler, canlı olanınkine dokunmaz;
/// canlı iş sonra başarıyla biter.
#[test]
fn cleanup_between_two_real_processes_spares_the_live_one() {
    let data = tempfile::tempdir().unwrap();
    let (_d, src_dir, out_live) = src_and_out();
    let out_dead = src_dir.parent().unwrap().join("cikti2");
    fs::create_dir(&out_dead).unwrap();
    let src = video(&src_dir);
    // Çökecek işçi: ana süreçsiz, geçici dosyası oluşunca öldürülür.
    let dead = std::sync::Mutex::new(bare_worker(data.path(), &webm_job(&src, &out_dead)));
    assert!(wait_for(
        || !temp_names(&out_dead).is_empty(),
        Duration::from_secs(60)
    ));
    let mut dead_guard = KillAtEnd(Some(&dead));
    // Canlı işçi: ana süreçle (run_with) çalışıyor; geçici dosyası varken öteki öldürülür ve
    // temizlik yapılır.
    let mut c = cmd(None);
    c.env("PF_DATA_DIR", data.path());
    let swept = std::sync::Mutex::new(None);
    let r = run_with(
        c,
        &webm_job(&src, &out_live),
        &AtomicBool::new(false),
        &|_| {
            let mut s = swept.lock().unwrap();
            if s.is_none() && !temp_names(&out_live).is_empty() {
                let mut dead = dead.lock().unwrap();
                dead.kill().unwrap();
                dead.wait().unwrap();
                wait_closed(&out_dead);
                let live_temps = temp_names(&out_live);
                let sweep = pathfinder_lib::worker::sweep_stale_temps(data.path());
                *s = Some((sweep, live_temps.clone(), temp_names(&out_live)));
            }
        },
        Duration::from_secs(120),
    );
    assert!(matches!(r, Ok(Reply::Converted(_))), "{r:?}");
    dead_guard.0 = None;
    let (sweep, before, after) = swept.into_inner().unwrap().expect("temizlik yapılmadı");
    assert!(sweep.live >= 1, "{sweep:?}");
    assert!(!sweep.removed.is_empty(), "{sweep:?}");
    assert!(
        sweep.removed.iter().all(|p| p.starts_with(&out_dead)),
        "{sweep:?}"
    );
    assert_eq!(before, after, "canlı işin geçici dosyası silindi");
    assert_eq!(temp_names(&out_dead), Vec::<String>::new());
    assert_eq!(names(&out_live), ["klip.webm"]);
    assert_eq!(names(&src_dir), ["klip.mov"]);
    assert_eq!(journals(data.path()), Vec::<String>::new());
}

/// Test erken biterse (panik) başlatılan işçi arkada kalmasın.
struct KillAtEnd<'a>(Option<&'a std::sync::Mutex<std::process::Child>>);

impl Drop for KillAtEnd<'_> {
    fn drop(&mut self) {
        if let Some(c) = self.0 {
            let mut c = c.lock().unwrap_or_else(|e| e.into_inner());
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// Büyük resmin kodlanması tek bir uzun çağrıdır (108 MP PNG, rc4: AVIF 205 sn, GIF 49 sn sessiz).
/// Sessizlik sınırını aşması donma sayılmamalı.
#[test]
fn long_image_encoding_is_not_a_hang() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("buyuk.png");
    // Gürültülü küçük karo yinelenir: içerik kodlayıcı için en ağır türden, üretimi hızlı.
    let mut seed = 1u32;
    let tile = image::RgbImage::from_fn(200, 200, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [a, b, c, _] = seed.to_be_bytes();
        image::Rgb([a, b, c])
    });
    let mut img = image::RgbImage::new(2400, 1200);
    image::imageops::tile(&mut img, &tile);
    img.save(&src).unwrap();
    for (to, limit) in [(Format::Avif, 2000), (Format::Gif, 1000)] {
        let out = run_with(
            cmd(None),
            &conv(&src, to),
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_millis(limit),
        );
        assert!(matches!(out, Ok(Reply::Converted(_))), "{to:?}: {out:?}");
    }
    assert_eq!(names(d.path()), ["buyuk.avif", "buyuk.gif", "buyuk.png"]);
}
