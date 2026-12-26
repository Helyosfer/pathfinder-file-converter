//! Video dönüşümleri (ffmpeg). `PF_FFMPEG` sınanacak ffmpeg'i gösterir (geliştirirken
//! `/usr/bin/ffmpeg`, paketlenen `pf-ffmpeg` hazırsa o). Ayarlı değilse testler açık bir
//! iletiyle başarısız olur; sessizce geçmez.
//!
//! Çıktılar aynı ffmpeg'le denetlenir: akış dökümünden kodlama ve boyut, baştan sona
//! çözerek (`-f null`) süre. Test dosyaları `fixtures/README.md`'de.
//!
//! H.264 kodlaması (OpenH264) isteğe bağlı bir bileşendir: Cisco'nun resmi ikilisi depoda yoktur.
//! `PF_TEST_OPENH264` onun yolunu gösterirse H.264 dönüşümleri o bileşenle sınanır; ayarlı
//! değilse H.264 kodlaması gereken dönüşümlerin `needsH264` vermesi beklenir ve hangilerinin
//! atlandığı standart hataya ("ATLANDI (PF_TEST_OPENH264 yok): …") yazılır. Bileşensiz
//! `needsH264` her durumda ayrıca sınanır.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use pf_convert::openh264::H264Codec;
use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::Format::{self, *};

/// Atlanan sınamayı standart hataya yazar ve `PF_SKIP_LEDGER` dizini verilmişse deftere kaydeder
/// (`scripts/test-skips.py` test adı sayarak özetler). Doğrudan yazılır (`eprintln!` değil): libtest başarılı
/// sınamaların `eprintln!` çıktısını yutar, atlama sessiz kalırdı. `tam`: testin gövdesi hiç çalışmadı;
/// `kismi`: test çalıştı ama adı geçen alt beklenti çalışmadı. Değişken verilmezse `PF_TEST_OPENH264`.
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

fn ffmpeg() -> PathBuf {
    let p = std::env::var_os("PF_FFMPEG")
        .filter(|p| !p.is_empty())
        .expect(
            "PF_FFMPEG ayarlı değil: video testleri bir ffmpeg ister \
         (ör. PF_FFMPEG=/usr/bin/ffmpeg ya da scripts/build-ffmpeg.sh çıktısı)",
        );
    let p = PathBuf::from(p);
    assert!(
        p.is_file(),
        "PF_FFMPEG bir dosya göstermiyor: {}",
        p.display()
    );
    p
}

/// `PF_TEST_OPENH264`'teki Cisco ikilisi, yüklenmiş (mühürlü memfd). Ayarlıysa yüklenebilmeli:
/// yüklenemezse sınama sessizce atlanmaz, başarısız olur.
fn codec() -> Option<Arc<H264Codec>> {
    static C: OnceLock<Option<Arc<H264Codec>>> = OnceLock::new();
    C.get_or_init(|| {
        let p = std::env::var_os("PF_TEST_OPENH264").filter(|p| !p.is_empty())?;
        let c = H264Codec::load(Path::new(&p))
            .unwrap_or_else(|e| panic!("PF_TEST_OPENH264 yüklenemedi: {e:?}"));
        Some(Arc::new(c))
    })
    .clone()
}

/// CPU H.264 kodlaması sınanabilir mi: `PF_TEST_OPENH264` ayarlı ve yüklenebiliyor ya da Windows
/// (orada bileşen gerekmez, işletim sisteminin kodlayıcısı kullanılır).
fn h264() -> bool {
    cfg!(windows) || codec().is_some()
}

/// Varsayılan seçenekler + (varsa) H.264 bileşeni.
fn with_h264() -> Options {
    Options {
        h264: codec(),
        ..Options::default()
    }
}

/// Bileşen varsa onunla dönüştürür.
fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    ffmpeg();
    let cancel = AtomicBool::new(false);
    convert(src, to, &with_h264(), &Control::new(&cancel, &|_| {}))
}

/// H.264 bileşeni olmadan dönüştürür.
fn run_without_h264(src: &Path, to: Format) -> Result<Output, ConvertError> {
    ffmpeg();
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    )
}

fn fixture(dir: &Path, name: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let dst = dir.join(name);
    fs::copy(src, &dst).unwrap();
    dst
}

/// Testin içinde `lavfi` ile küçük bir video üretir (sınanan ffmpeg'le). `args` iki `lavfi`
/// girişinden sonra gelir (başka giriş ve çıkış seçenekleri); `video`/`audio` lavfi kaynakları.
fn lavfi(path: &Path, secs: f32, video: &str, audio: Option<&str>, args: &[&str]) {
    let mut c = Command::new(ffmpeg());
    c.args([
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
    ])
    // Süre kaynağa yazılır (`testsrc2=…:d=2`); ardından süzgeç zinciri gelebilir.
    .arg(match video.split_once(',') {
        Some((src, chain)) => format!("{src}:d={secs},{chain}"),
        None => format!("{video}:d={secs}"),
    });
    if let Some(a) = audio {
        c.args(["-f", "lavfi", "-i"])
            .arg(format!("{a}:duration={secs}"));
    }
    c.args(args);
    c.args(["-fflags", "+bitexact", "-map_metadata:g", "-1"]);
    let mut out = std::ffi::OsString::from("file:");
    out.push(path);
    let o = c.arg(out).output().unwrap();
    assert!(
        o.status.success(),
        "{}: {}",
        path.display(),
        String::from_utf8_lossy(&o.stderr)
    );
}

const TESTSRC: &str = "testsrc2=s=160x120:r=25";
const SINE: &str = "sine=f=440:sample_rate=44100";

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Çıktının denetimi: akışlar dökümden, süre baştan sona çözülerek.
#[derive(Debug, Default)]
struct Info {
    video: Option<String>,
    width: u32,
    height: u32,
    fps: f64,
    rotation: Option<f64>,
    audio: Vec<String>,
    /// Ses örnek hızı ve kanal düzeni (ilk ses akışı).
    audio_desc: String,
    /// Çözülerek bulunan süre (sn).
    duration: f64,
    frames: u64,
    dump: String,
}

fn info(path: &Path) -> Info {
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(path);
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(&arg)
        .output()
        .unwrap();
    let dump = String::from_utf8_lossy(&out.stderr).into_owned();
    let mut i = Info {
        dump: dump.clone(),
        ..Info::default()
    };
    for line in dump.lines() {
        let l = line.trim();
        if l.starts_with("Stream #0:") {
            if let Some(v) = l.split("Video: ").nth(1) {
                if l.contains("(attached pic)") {
                    continue;
                }
                i.video = Some(v.split([' ', ',']).next().unwrap().to_string());
                for f in v.split(", ") {
                    let first = f.split(' ').next().unwrap();
                    if let Some((w, h)) = first.split_once('x') {
                        if let (Ok(w), Ok(h)) = (w.parse(), h.parse()) {
                            if i.width == 0 {
                                (i.width, i.height) = (w, h);
                            }
                        }
                    }
                    if let Some(r) = f.strip_suffix(" fps") {
                        i.fps = r.parse().unwrap_or(0.0);
                    }
                }
            } else if let Some(a) = l.split("Audio: ").nth(1) {
                if i.audio.is_empty() {
                    i.audio_desc = a.to_string();
                }
                i.audio
                    .push(a.split([' ', ',']).next().unwrap().to_string());
            }
        } else if let Some(r) = l.split("rotation of ").nth(1) {
            i.rotation = r.split(' ').next().and_then(|x| x.parse().ok());
        }
    }
    // Baştan sona çöz: bozuk ya da eksik çıktı burada hata verir.
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(&arg)
        .args(["-map", "0", "-progress", "pipe:1", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{} çözülemedi: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if let Some(v) = line.strip_prefix("out_time_us=") {
            if let Ok(us) = v.parse::<i64>() {
                i.duration = us as f64 / 1e6;
            }
        } else if let Some(v) = line.strip_prefix("frame=") {
            i.frames = v.parse().unwrap_or(0);
        }
    }
    i
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// Bir kaynaktan bir hedefe beklenen akışlar.
struct Expect {
    to: Format,
    video: Option<&'static str>,
    audio: Option<&'static str>,
}

const fn e(to: Format, video: Option<&'static str>, audio: Option<&'static str>) -> Expect {
    Expect { to, video, audio }
}

/// Kaynağın tablodaki her hedefi: üretilen dosya beklenen kodlamalarda, 160×120 ve kaynağın
/// süresinde (±0,1 sn). H.264 kodlaması gerekenler bileşensiz her zaman `needsH264` verir ve
/// arkada dosya bırakmaz; bileşen yoksa (`PF_TEST_OPENH264`) kodlamaları atlanır.
fn every_target(name: &str, src_duration: f64, expect: &[Expect]) {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), name);
    let from = pf_core::detect(&src).unwrap().format;
    // Tablodaki her hedef sınanır, fazlası yok.
    let mut listed: Vec<Format> = pf_core::targets(from).iter().map(|t| t.0).collect();
    let mut tested: Vec<Format> = expect.iter().map(|x| x.to).collect();
    listed.sort();
    tested.sort();
    assert_eq!(listed, tested, "{name}: tablo ile test listesi ayrı");

    for x in expect {
        let needs_h264 = x.video == Some("h264")
            && !matches!(
                name,
                "clip.mp4" | "clip.mkv" | "clip.mov" | "clip.ts" | "rotated.mp4"
            );
        if needs_h264 && !cfg!(windows) {
            // Bileşensiz: ffmpeg kodlamaya hiç başlamadan `needsH264`, yeni dosya yok.
            let before = files_in(d.path());
            assert_eq!(
                run_without_h264(&src, x.to),
                Err(ConvertError::NeedsH264),
                "{name} → {:?}",
                x.to
            );
            assert_eq!(files_in(d.path()), before, "{name} → {:?}", x.to);
            if !h264() {
                atlandi!(kismi, "{name} → {} H.264 kodlaması", x.to.label());
                continue;
            }
        }
        // H.264 kodlaması gerekmeyen rota bileşensiz sınanır: onsuz da çalışmalı.
        let r = if needs_h264 {
            run(&src, x.to)
        } else {
            run_without_h264(&src, x.to)
        };
        let out = r.unwrap_or_else(|e| panic!("{name} → {:?}: {e:?}", x.to));
        let f = &out.files[0];
        assert_eq!(f.extension().unwrap(), x.to.ext(), "{name} → {:?}", x.to);
        let i = info(f);
        let ctx = format!("{name} → {:?}\n{}", x.to, i.dump);
        assert_eq!(i.video.as_deref(), x.video, "{ctx}");
        assert_eq!(i.audio.first().map(String::as_str), x.audio, "{ctx}");
        if x.video.is_some() {
            assert_eq!((i.width, i.height), (160, 120), "{ctx}");
        }
        assert!(
            close(i.duration, src_duration, 0.1),
            "{ctx}: süre {}",
            i.duration
        );
    }
    // Arkada geçici dosya yok.
    assert!(
        files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")),
        "{:?}",
        files_in(d.path())
    );
}

#[test]
fn detects_video_fixtures() {
    let d = tempfile::tempdir().unwrap();
    for (name, f) in [
        ("clip.ts", Ts),
        ("clip.mp4", Mp4),
        ("clip.mov", Mov),
        ("clip.mkv", Mkv),
        ("clip.webm", Webm),
        ("clip.avi", Avi),
        ("rotated.mp4", Mp4),
        ("hdr.mp4", Mp4),
        ("audio_only.webm", Webm),
        ("long.mkv", Mkv),
    ] {
        let p = fixture(d.path(), name);
        let got = pf_core::detect(&p).unwrap();
        assert_eq!(got.format, f, "{name}");
        assert!(!got.ext_mismatch, "{name}");
    }
}

#[test]
fn mp4_to_every_target() {
    every_target(
        "clip.mp4",
        2.0,
        &[
            e(Mp3, None, Some("mp3")),
            e(Gif, Some("gif"), None),
            e(Webm, Some("vp9"), Some("opus")),
            e(Mov, Some("h264"), Some("aac")),
            e(M4a, None, Some("aac")),
            e(Mkv, Some("h264"), Some("aac")),
            e(Wav, None, Some("pcm_s16le")),
            e(Flac, None, Some("flac")),
            e(Ogg, None, Some("vorbis")),
            e(Avi, Some("mpeg4"), Some("ac3")),
        ],
    );
}

#[test]
fn mov_to_every_target() {
    // Ses PCM (kamera MOV'u gibi): MKV'ye olduğu gibi, MP4'e AAC olarak.
    every_target(
        "clip.mov",
        2.0,
        &[
            e(Mp4, Some("h264"), Some("aac")),
            e(Mp3, None, Some("mp3")),
            e(Gif, Some("gif"), None),
            e(Webm, Some("vp9"), Some("opus")),
            e(M4a, None, Some("aac")),
            e(Mkv, Some("h264"), Some("pcm_s16le")),
            e(Wav, None, Some("pcm_s16le")),
            e(Flac, None, Some("flac")),
            e(Ogg, None, Some("vorbis")),
            e(Avi, Some("mpeg4"), Some("ac3")),
        ],
    );
}

#[test]
fn mkv_to_every_target() {
    every_target(
        "clip.mkv",
        2.0,
        &[
            e(Mp4, Some("h264"), Some("aac")),
            e(Mp3, None, Some("mp3")),
            e(Webm, Some("vp9"), Some("opus")),
            e(Mov, Some("h264"), Some("aac")),
            e(M4a, None, Some("aac")),
            e(Gif, Some("gif"), None),
            e(Wav, None, Some("pcm_s16le")),
            e(Flac, None, Some("flac")),
            e(Ogg, None, Some("vorbis")),
            e(Avi, Some("mpeg4"), Some("ac3")),
        ],
    );
}

#[test]
fn webm_to_every_target() {
    every_target(
        "clip.webm",
        2.0,
        &[
            e(Mp4, Some("h264"), Some("aac")),
            e(Mp3, None, Some("mp3")),
            e(Gif, Some("gif"), None),
            e(Mov, Some("h264"), Some("aac")),
            e(M4a, None, Some("aac")),
            e(Mkv, Some("vp9"), Some("opus")),
            e(Wav, None, Some("pcm_s16le")),
            e(Flac, None, Some("flac")),
            e(Ogg, None, Some("vorbis")),
            e(Avi, Some("mpeg4"), Some("ac3")),
        ],
    );
}

#[test]
fn avi_to_every_target() {
    every_target(
        "clip.avi",
        2.0,
        &[
            e(Mp4, Some("h264"), Some("aac")),
            e(Mp3, None, Some("mp3")),
            e(Mkv, Some("mpeg4"), Some("mp3")),
            e(Webm, Some("vp9"), Some("opus")),
            e(Mov, Some("h264"), Some("aac")),
            e(Gif, Some("gif"), None),
            e(M4a, None, Some("aac")),
            e(Wav, None, Some("pcm_s16le")),
            e(Flac, None, Some("flac")),
            e(Ogg, None, Some("vorbis")),
        ],
    );
}

#[test]
fn video_to_flac_and_ogg_checks_duration_channels_surround_and_no_audio() {
    let d = tempfile::tempdir().unwrap();
    // 5.1 kanallı, 48 kHz ses içeren 2 sn'lik sentetik MKV üret.
    let surround_src = d.path().join("surround.mkv");
    let st = Command::new(ffmpeg())
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x120:r=25:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:sample_rate=48000:duration=2",
            "-filter_complex",
            "[1:a]pan=5.1|FL=c0|FR=c0|FC=c0|LFE=c0|BL=c0|BR=c0[a]",
            "-map",
            "0:v",
            "-map",
            "[a]",
            "-c:v",
            "mpeg4",
            "-q:v",
            "8",
            "-c:a",
            "flac",
        ])
        .arg(&surround_src)
        .status()
        .unwrap();
    assert!(st.success());
    let src_bytes_before = fs::read(&surround_src).unwrap();

    for (target, expected_codec) in [(Flac, "flac"), (Ogg, "vorbis")] {
        let out_dir = tempfile::tempdir().unwrap();
        let out = pf_convert::convert(
            &surround_src,
            target,
            &Options {
                out_dir: Some(out_dir.path().to_path_buf()),
                ..Options::default()
            },
            &Control::new(&AtomicBool::new(false), &|_| {}),
        )
        .unwrap();
        assert_eq!(out.files.len(), 1);
        let f = &out.files[0];
        let i = info(f);
        assert_eq!(i.video, None, "{target:?} ses-only olmalı");
        assert_eq!(i.audio, [expected_codec], "{target:?}: {}", i.dump);
        assert!(
            close(i.duration, 2.0, 0.1),
            "{target:?} süre: {}",
            i.duration
        );
        assert!(
            i.audio_desc.contains("48000 Hz"),
            "{target:?} örnekleme hızı: {}",
            i.audio_desc
        );
        assert!(
            i.audio_desc.contains("5.1"),
            "{target:?} 5.1 kanal düzeni korunmalı: {}",
            i.audio_desc
        );
        assert_eq!(
            files_in(out_dir.path()),
            [format!("surround.{}", target.ext())]
        );
    }
    // Kaynak dosya hiç değişmedi.
    assert_eq!(fs::read(&surround_src).unwrap(), src_bytes_before);

    // Sesi olmayan videoda `noAudio` hatası ve 0 artık dosya.
    let silent = fixture(d.path(), "hdr.mp4");
    for target in [Flac, Ogg] {
        let out_dir = tempfile::tempdir().unwrap();
        let res = pf_convert::convert(
            &silent,
            target,
            &Options {
                out_dir: Some(out_dir.path().to_path_buf()),
                ..Options::default()
            },
            &Control::new(&AtomicBool::new(false), &|_| {}),
        );
        assert_eq!(res, Err(ConvertError::NoAudio), "{target:?}");
        assert!(files_in(out_dir.path()).is_empty(), "{target:?}");
    }
}

/// Paketlerin özeti: akış kopyalandıysa kaynakla bit bit aynıdır.
fn packet_md5(path: &Path, stream: &str) -> String {
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(path);
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(&arg)
        .args(["-map", stream, "-c", "copy", "-f", "md5", "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn ts_to_every_target() {
    every_target(
        "clip.ts",
        2.0,
        &[
            e(Mp4, Some("h264"), Some("aac")),
            e(Mp3, None, Some("mp3")),
            e(Mkv, Some("h264"), Some("aac")),
            e(Webm, Some("vp9"), Some("opus")),
            e(Mov, Some("h264"), Some("aac")),
            e(M4a, None, Some("aac")),
            e(Gif, Some("gif"), None),
            e(Wav, None, Some("pcm_s16le")),
            e(Flac, None, Some("flac")),
            e(Ogg, None, Some("vorbis")),
            e(Avi, Some("mpeg4"), Some("ac3")),
        ],
    );
}

/// İndirilmiş film MP4'e yeniden kodlanmadan geçer: çözülen her kare ve ses aynıdır.
#[test]
fn ts_to_mp4_keeps_every_frame() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.ts");
    let out = run_without_h264(&src, Mp4).unwrap();
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    let decoded = |path: &Path, stream: &str| {
        let out = Command::new(ffmpeg())
            .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
            .arg(path)
            .args(["-map", stream, "-fps_mode", "passthrough", "-f", "md5", "-"])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    for stream in ["0:v", "0:a"] {
        assert_eq!(decoded(&src, stream), decoded(&out.files[0], stream));
    }
}

/// Çekişi zayıf yayında bir karenin zamanı bozulabilir. 13 saat ileri yazılmış tek kare MP4'e kopyayı düşürüyor, öteki
/// hedeflerde ondan sonraki kareleri sessizce yok ediyordu.
#[test]
fn a_damaged_time_does_not_spoil_the_recording() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.ts");
    let mut b = fs::read(&src).unwrap();
    // Görüntü akışında (0x100) gösterme ve çözme zamanı ayrı yazılmış karelerden biri.
    let time = |p: &[u8]| {
        let start = 4 + if p[3] & 0x20 != 0 {
            1 + usize::from(p[4])
        } else {
            0
        };
        let frame = p[1] & 0x5F == 0x41 && p[2] == 0 && p[start + 7] & 0xC0 == 0xC0;
        frame.then_some(start + 9)
    };
    let packets = b.as_chunks_mut::<188>().0.iter_mut();
    let (at, packet) = packets.filter_map(|p| Some((time(p)?, p))).nth(8).unwrap();
    packet[at] ^= 0x08;
    fs::write(&src, b).unwrap();
    for (to, frames) in [(Mp4, 50), (Mkv, 50), (Webm, 50), (Avi, 50), (Gif, 30)] {
        let out = run_without_h264(&src, to).unwrap_or_else(|e| panic!("{to:?}: {e}"));
        let i = info(&out.files[0]);
        assert_eq!(i.frames, frames, "{to:?}");
        assert!(close(i.duration, 2.0, 0.1), "{to:?}: {}", i.duration);
    }
}

/// Tarak izi: üstündeki ve altındaki satırdan çok farklı piksellerin payı.
fn combs(path: &Path) -> f64 {
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v", "-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let (w, h) = (160, 120);
    let mut comb = 0;
    for f in out.stdout.chunks_exact(w * h) {
        for i in w..w * (h - 1) {
            let [up, at, down] = [i - w, i, i + w].map(|n| i32::from(f[n]));
            comb += usize::from((2 * at - up - down).abs() > 150);
        }
    }
    comb as f64 / out.stdout.len() as f64
}

/// TV yayınında ve eski kamera kaydında karenin tek ve çift satırları farklı anlara aittir. Yeniden kodlanırken
/// birleştirilmezse hareket eden kenarlar tarak gibi görünür.
#[test]
fn interlaced_recordings_come_out_without_combs() {
    let d = tempfile::tempdir().unwrap();
    let (w, h) = (160, 120);
    // Her alanda 4 piksel sağa kayan çubuklar.
    let field = |n: usize, line: usize| 4 * (2 * n + line % 2);
    let pixel = |n: usize, i: usize| match (i % w + 800 - field(n, i / w)) % 80 < 40 {
        true => 235u8,
        false => 16,
    };
    let raw: Vec<u8> = (0..50)
        .flat_map(|n| (0..w * h).map(move |i| pixel(n, i)))
        .collect();
    fs::write(d.path().join("a.gray"), raw).unwrap();
    let src = d.path().join("yayin.ts");
    let made = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-f", "rawvideo"])
        .args(["-pix_fmt", "gray", "-s", "160x120", "-r", "25", "-i"])
        .arg(d.path().join("a.gray"))
        .args(["-vf", "setfield=tff,format=yuv420p", "-c:v", "mpeg2video"])
        .args(["-flags", "+ildct+ilme", "-b:v", "4M"])
        .arg(&src)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(combs(&src) > 0.02, "{}", combs(&src));
    let mut targets = vec![Avi, Webm, Gif];
    targets.extend(h264().then_some(Mp4));
    for to in targets {
        let out = run(&src, to).unwrap();
        let (left, i) = (combs(&out.files[0]), info(&out.files[0]));
        assert!(left < 0.002, "{to:?}: {left}");
        // GIF saniyede en çok 15 karedir.
        assert_eq!(i.frames, if to == Gif { 30 } else { 50 }, "{to:?}");
        assert!(close(i.duration, 2.0, 0.1), "{to:?}: {}", i.duration);
    }
    // Yayın düz görüntüyle başlayıp sonra taramalıya dönebilir.
    let plain = d.path().join("duz.ts");
    lavfi(
        &plain,
        1.0,
        TESTSRC,
        None,
        &["-c:v", "mpeg2video", "-b:v", "4M"],
    );
    let mixed = [fs::read(&plain).unwrap(), fs::read(&src).unwrap()].concat();
    fs::write(&plain, mixed).unwrap();
    let out = run(&plain, Avi).unwrap();
    assert!(combs(&out.files[0]) < 0.01, "{}", combs(&out.files[0]));
    // MKV'ye olduğu gibi geçer; oynatıcı satırları kendisi birleştirir.
    let kept = run(&src, Mkv).unwrap();
    assert_eq!(packet_md5(&src, "0:v"), packet_md5(&kept.files[0], "0:v"));
}

/// Yayın kaydında ses görüntüden sonra başlayabilir. AVI'de zaman yazmaz: başa sessizlik konmazsa ses öne kayar.
#[test]
fn sound_that_starts_late_stays_in_step() {
    let d = tempfile::tempdir().unwrap();
    for codec in ["mp2", "ac3"] {
        let src = d.path().join(format!("{codec}.ts"));
        let made = Command::new(ffmpeg())
            .args([
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
            ])
            .args([
                "testsrc2=s=160x120:r=25:d=3",
                "-itsoffset",
                "1",
                "-f",
                "lavfi",
            ])
            .args(["-i", "sine=d=2", "-c:v", "mpeg2video", "-c:a", codec])
            .arg(&src)
            .status()
            .unwrap();
        assert!(made.success());
        for to in [Avi, Mkv, Webm] {
            let out = run(&src, to).unwrap();
            let sound = Command::new(ffmpeg())
                .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
                .arg(&out.files[0])
                .args(["-map", "0:v", "-f", "null", "-", "-map", "0:a", "-af"])
                .args([
                    "aresample=8000:async=1:first_pts=0",
                    "-ac",
                    "1",
                    "-f",
                    "s16le",
                    "-",
                ])
                .output()
                .unwrap();
            let loud = |b: &[u8; 2]| i16::from_le_bytes(*b).unsigned_abs() > 500;
            let first = sound
                .stdout
                .as_chunks::<2>()
                .0
                .iter()
                .position(loud)
                .unwrap();
            let at = first as f64 / 8000.0;
            assert!(close(at, 1.0, 0.08), "{codec} → {to:?}: {at} sn");
        }
    }
}

#[test]
fn mkv_to_mp4_copies_streams() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.mkv");
    let t = Instant::now();
    let out = run(&src, Mp4).unwrap();
    let took = t.elapsed();
    let f = &out.files[0];
    assert_eq!(f, &d.path().join("clip.mp4"));
    assert_eq!(packet_md5(&src, "0:v"), packet_md5(f, "0:v"));
    assert_eq!(packet_md5(&src, "0:a"), packet_md5(f, "0:a"));
    // Kopya yeniden kodlamadan çok hızlıdır (hata ayıklama derlemesinde bile).
    assert!(took.as_secs_f64() < 3.0, "{took:?}");
}

#[test]
fn rotation_is_kept_on_copy_and_applied_on_encode() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "rotated.mp4");
    assert_eq!(info(&src).rotation.map(f64::abs), Some(90.0));

    // Kopya: kodlanmış kareler aynı, döndürme bilgisi korunur.
    let mov = run(&src, Mov).unwrap();
    let i = info(&mov.files[0]);
    assert_eq!((i.width, i.height), (160, 120));
    assert_eq!(i.rotation.map(f64::abs), Some(90.0), "{}", i.dump);

    // Kodlama: kareler döndürülür, döndürme bilgisi kalmaz.
    for to in [Webm, Gif, Avi] {
        let out = run(&src, to).unwrap();
        let i = info(&out.files[0]);
        assert_eq!((i.width, i.height), (120, 160), "{to:?}\n{}", i.dump);
        assert!(i.rotation.is_none_or(|r| r == 0.0), "{to:?}\n{}", i.dump);
    }
}

/// Zaman kodu izi (`tmcd`) olan MOV (GoPro, iPhone ProRes, çoğu kamera): ffmpeg 9 izin
/// başvurduğu akışları bir "Stream group" altında basar. Video ve ses yine bulunmalı, veri izi
/// çıktıya taşınmamalı.
#[test]
fn timecode_track_does_not_hide_streams() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("kamera.mov");
    lavfi(
        &src,
        2.0,
        TESTSRC,
        Some(SINE),
        &[
            "-c:v",
            "mpeg4",
            "-q:v",
            "5",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-timecode",
            "11:26:51:05",
            "-f",
            "mov",
        ],
    );
    assert!(info(&src).dump.contains("tmcd"), "{}", info(&src).dump);
    for (to, video, audio) in [
        (Mkv, Some("mpeg4"), Some("aac")),
        (Avi, Some("mpeg4"), Some("ac3")),
        (Webm, Some("vp9"), Some("opus")),
        (Gif, Some("gif"), None),
        (Mp3, None, Some("mp3")),
        (M4a, None, Some("aac")),
    ] {
        let out = run(&src, to).unwrap_or_else(|e| panic!("{to:?}: {e:?}"));
        let i = info(&out.files[0]);
        assert_eq!(i.video.as_deref(), video, "{to:?}\n{}", i.dump);
        assert_eq!(
            i.audio.first().map(String::as_str),
            audio,
            "{to:?}\n{}",
            i.dump
        );
        assert!(!i.dump.contains("Data:"), "{to:?}\n{}", i.dump);
        assert!(close(i.duration, 2.0, 0.1), "{to:?}: {}", i.duration);
    }
}

/// B kareli MPEG-4 (Xvid/DivX) AVI: paketlerin sunum zamanı yoktur; MKV'ye kopyada zaman
/// damgası üretilmezse muxer reddeder ve iş gereksiz yere kodlamaya düşerdi.
#[test]
fn avi_with_b_frames_is_copied() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("divx.avi");
    lavfi(
        &src,
        2.0,
        TESTSRC,
        Some(SINE),
        &[
            "-c:v",
            "mpeg4",
            "-bf",
            "2",
            "-q:v",
            "5",
            "-vtag",
            "XVID",
            "-c:a",
            "libmp3lame",
            "-ac",
            "2",
            "-f",
            "avi",
        ],
    );
    let out = run(&src, Mkv).unwrap();
    let f = &out.files[0];
    let i = info(f);
    assert_eq!(i.video.as_deref(), Some("mpeg4"), "{}", i.dump);
    assert_eq!(i.audio, ["mp3"], "{}", i.dump);
    assert_eq!(packet_md5(&src, "0:v"), packet_md5(f, "0:v"));
    assert_eq!(packet_md5(&src, "0:a"), packet_md5(f, "0:a"));
    assert_eq!(i.frames, 50);
    assert!(close(i.duration, 2.0, 0.1), "{}", i.duration);
}

/// Bölümlü MKV (`titles`: bölüm başlıkları; boşsa başlıksız).
fn chaptered_mkv(dir: &Path, name: &str, titles: [&str; 2]) -> PathBuf {
    let meta = dir.join(format!("{name}.txt"));
    let mut m = String::from(";FFMETADATA1\n");
    for (i, t) in titles.iter().enumerate() {
        m += &format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\n",
            i * 1000,
            i * 1000 + 1000
        );
        if !t.is_empty() {
            m += &format!("title={t}\n");
        }
    }
    fs::write(&meta, m).unwrap();
    let src = dir.join(format!("{name}.mkv"));
    let mut meta_arg = std::ffi::OsString::from("file:");
    meta_arg.push(&meta);
    lavfi(
        &src,
        2.0,
        TESTSRC,
        Some(SINE),
        &[
            "-f",
            "ffmetadata",
            "-i",
            meta_arg.to_str().unwrap(),
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map_chapters",
            "2",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-f",
            "matroska",
        ],
    );
    assert!(
        info(&src).dump.contains("Chapter #0:1"),
        "{}",
        info(&src).dump
    );
    src
}

/// Bölümler (MKV'de sık) başlıklarıyla taşınır. Önceden başlıklar genel meta veriyle birlikte
/// atılıyor, MP4/MOV'a var olmayan bir QuickTime bölüm izine başvuru yazılıyordu. ffmpeg
/// başlıksız bölümde aynı bozuk başvuruyu yine yazdığından MP4/MOV/M4A'ya o zaman bölüm
/// taşınmaz.
#[test]
fn chapters_keep_their_titles() {
    let d = tempfile::tempdir().unwrap();
    let titled = chaptered_mkv(d.path(), "bolumlu", ["Giriş", "Son"]);
    let untitled = chaptered_mkv(d.path(), "basliksiz", ["", ""]);
    for to in [Mp4, Mov, Webm, M4a] {
        for src in [&titled, &untitled] {
            let out = match run(src, to) {
                Err(ConvertError::NeedsH264) if !h264() => {
                    atlandi!(kismi, "bölümler → {to:?}");
                    continue;
                }
                r => r.unwrap_or_else(|e| panic!("{to:?}: {e:?}")),
            };
            let i = info(&out.files[0]);
            let ctx = format!("{} → {to:?}\n{}", src.display(), i.dump);
            assert!(!i.dump.contains("chapter track"), "{ctx}");
            if src == &titled {
                assert!(i.dump.contains("Chapter #0:1"), "{ctx}");
                assert!(i.dump.contains("Giriş"), "{ctx}");
            } else {
                assert_eq!(i.dump.contains("Chapter #0:1"), to == Webm, "{ctx}");
            }
        }
    }
}

/// Yalnızca ilk ses akışını çözüp süresi (sn).
fn audio_seconds(path: &Path) -> f64 {
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(path);
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(&arg)
        .args(["-map", "0:a:0", "-progress", "pipe:1", "-f", "null", "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("out_time_us=")?.parse::<i64>().ok())
        .unwrap() as f64
        / 1e6
}

/// Sesin zaman damgalarında boşluk (telefon kaydedicisinin yük altında düşürdüğü ses kareleri,
/// birleştirilmiş kayıtlar): ses kodlanırken boşluk sessizlikle doldurulmalı. Yoksa örnekler
/// art arda yazılır, boşluktan sonraki ses görüntünün önüne geçer (burada 0,3 sn; 12 dk'lık
/// birleştirilmiş bir dosyada 0,64 sn ölçüldü).
#[test]
fn audio_timestamp_gaps_keep_sync() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("bosluklu.mkv");
    lavfi(
        &src,
        4.0,
        TESTSRC,
        Some(SINE),
        &[
            "-af",
            "asetpts=PTS+gte(T\\,2)*0.3/TB",
            "-c:v",
            "mpeg4",
            "-c:a",
            "aac",
            "-f",
            "matroska",
        ],
    );
    for to in [Wav, Mp3, Avi, Webm, M4a] {
        let out = run(&src, to).unwrap_or_else(|e| panic!("{to:?}: {e:?}"));
        let a = audio_seconds(&out.files[0]);
        assert!(close(a, 4.3, 0.06), "{to:?}: ses {a} sn");
    }
}

/// GIF'in ilk geçişi (karelerden palet örneklemek) de ilerleme bildirir (0,05 → 0,3): uzun 4K
/// kaynakta yavaş bir bilgisayarda bu geçiş dakikalar sürebilir; sessiz kalırsa işçiyi izleyen
/// ana süreç işi donmuş sanıp öldürür (120 sn). Geçişin son ilerleme bloğu her zaman gelir.
#[test]
fn gif_palette_pass_reports_progress() {
    ffmpeg();
    let d = tempfile::tempdir().unwrap();
    for name in ["clip.mp4", "long.mkv"] {
        let src = fixture(d.path(), name);
        let seen = Mutex::new(Vec::new());
        let cancel = AtomicBool::new(false);
        let progress = |p: f32| seen.lock().unwrap().push(p);
        convert(
            &src,
            Gif,
            &Options::default(),
            &Control::new(&cancel, &progress),
        )
        .unwrap();
        let seen = seen.into_inner().unwrap();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{name}: {seen:?}");
        assert!(
            seen.iter().any(|p| *p > 0.1 && *p < 0.3),
            "{name}: {seen:?}"
        );
        assert_eq!(seen.last(), Some(&1.0), "{name}");
    }
    assert!(files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")));
}

#[test]
fn gif_limits() {
    // 800×120, 30 kare/sn, 32 sn; klasör adında `%` (ffmpeg resim dizisi kalıbı sanmasın).
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("100% %d");
    fs::create_dir(&dir).unwrap();
    let src = fixture(&dir, "long.mkv");
    let out = run(&src, Gif).unwrap();
    assert_eq!(out.files[0], dir.join("long.gif"));
    let i = info(&out.files[0]);
    assert_eq!(i.video.as_deref(), Some("gif"));
    assert_eq!((i.width, i.height), (640, 96), "{}", i.dump);
    assert!(close(i.duration, 30.0, 0.1), "süre {}", i.duration);
    assert!(i.frames <= 15 * 30 + 1, "{} kare", i.frames);
    assert!(i.frames >= 15 * 30 - 1, "{} kare", i.frames);

    // Küçük ve yavaş kaynak büyütülmez, kare hızı artırılmaz.
    let src = fixture(d.path(), "clip.mp4");
    let i = info(&run(&src, Gif).unwrap().files[0]);
    assert_eq!((i.width, i.height), (160, 120));
    assert!(i.frames <= 30 && i.frames >= 29, "{} kare", i.frames);
}

/// Duraklayan ekran kaydında kareler arasında dakikalar olabilir (bozuk yayında saatler). Aradaki boşluk kareyle
/// dolduruluyordu: GIF dakikalarca sürüyor, bellek tükeniyordu.
#[test]
fn a_gif_ends_after_thirty_seconds_even_in_a_paused_recording() {
    let d = tempfile::tempdir().unwrap();
    for (rate, gap) in [(30, 300), (10, 300)] {
        let src = d.path().join(format!("{rate}.mkv"));
        let pause = format!("setpts='if(gte(T,2),PTS+{gap}/TB,PTS)'");
        let video = format!("testsrc2=s=160x120:r={rate}");
        let made = Command::new(ffmpeg())
            .args([
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
            ])
            .args([&format!("{video}:d=4,{pause}"), "-fps_mode", "passthrough"])
            .args(["-c:v", "mpeg4", "-q:v", "5"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(info(&src).duration > 300.0);
        let i = info(&run(&src, Gif).unwrap().files[0]);
        assert!(i.duration < 30.2, "{rate}: {} sn", i.duration);
        assert!(i.frames >= 20, "{rate}: {} kare", i.frames);
    }
}

#[test]
fn audio_extraction() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.mp4");
    let mp3 = run(&src, Mp3).unwrap();
    let i = info(&mp3.files[0]);
    assert_eq!(i.video, None);
    assert_eq!(i.audio, ["mp3"]);
    assert!(
        i.audio_desc.contains("44100 Hz, stereo"),
        "{}",
        i.audio_desc
    );
    assert!(close(i.duration, 2.0, 0.1), "{}", i.duration);
    // Ses motorumuzun MP3'ü: LAME/Xing karesi (boşluksuz çalma, doğru süre).
    let b = fs::read(&mp3.files[0]).unwrap();
    assert!(b.windows(4).any(|w| w == b"Xing" || w == b"Info"));

    let wav = run(&src, Wav).unwrap();
    let i = info(&wav.files[0]);
    assert_eq!(i.audio, ["pcm_s16le"]);
    assert!(close(i.duration, 2.0, 0.05), "{}", i.duration);

    // PCM MOV → WAV: kayıpsız; örnek hızı ve tek kanal korunur.
    let mov = fixture(d.path(), "clip.mov");
    let i = info(&run(&mov, Wav).unwrap().files[0]);
    assert!(i.audio_desc.contains("22050 Hz, mono"), "{}", i.audio_desc);

    // M4A: kaynaktaki AAC kopyalanır.
    let m4a = run(&src, M4a).unwrap();
    assert_eq!(packet_md5(&src, "0:a"), packet_md5(&m4a.files[0], "0:a"));

    // Videoda ses yoksa.
    let hdr = fixture(d.path(), "hdr.mp4");
    assert_eq!(run(&hdr, Mp3), Err(ConvertError::NoAudio));
    assert_eq!(run(&hdr, M4a), Err(ConvertError::NoAudio));
    assert!(files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")));
}

/// 1 sn, 44,1 kHz stereo 16 bit WAV.
fn wav(path: &Path) {
    let rate = 44100u32;
    let mut data = Vec::new();
    for n in 0..rate {
        let t = n as f32 / rate as f32;
        for f in [440.0f32, 660.0] {
            let s = ((t * f * std::f32::consts::TAU).sin() * 16000.0) as i16;
            data.extend_from_slice(&s.to_le_bytes());
        }
    }
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(&data);
    fs::write(path, b).unwrap();
}

#[test]
fn m4a_from_audio_sources() {
    let d = tempfile::tempdir().unwrap();
    let w = d.path().join("ton.wav");
    wav(&w);
    let flac = run(&w, Flac).unwrap().files.remove(0);
    let sources = [
        fixture(d.path(), "tone.mp3"),
        fixture(d.path(), "tone.ogg"),
        w.clone(),
        flac,
    ];
    for src in &sources {
        let out = run(src, M4a).unwrap();
        let f = &out.files[0];
        assert_eq!(f.extension().unwrap(), "m4a");
        let i = info(f);
        assert_eq!(i.video, None, "{}", i.dump);
        assert_eq!(i.audio, ["aac"], "{}", i.dump);
        assert!(i.audio_desc.contains("stereo"), "{}", i.audio_desc);
        assert!(
            close(i.duration, 1.0, 0.1),
            "{}: {}",
            src.display(),
            i.duration
        );
        // Ses motorumuz M4A'yı geri okuyabilir (M4A → MP3).
        run(f, Mp3).unwrap();
    }
    // MP3'ün etiketleri varsayılanda taşınmaz (metadata koruma kapalı) ...
    let i = info(&d.path().join("tone.m4a"));
    assert!(!i.dump.contains("Başlık"), "{}", i.dump);
    assert!(!i.dump.contains("Sanatçı"), "{}", i.dump);
    // ... gelişmiş modda istenirse taşınır.
    let mp3 = sources
        .iter()
        .find(|p| p.extension().unwrap() == "mp3")
        .unwrap();
    let kept = run_keeping_metadata(mp3, M4a).unwrap().files.remove(0);
    let i = info(&kept);
    assert!(i.dump.contains("Başlık"), "{}", i.dump);
    assert!(i.dump.contains("Sanatçı"), "{}", i.dump);
}

#[test]
fn audio_only_webm() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "audio_only.webm");
    assert_eq!(run(&src, Gif), Err(ConvertError::NoVideo));
    let i = info(&run(&src, Mp3).unwrap().files[0]);
    assert_eq!(i.audio, ["mp3"]);
    // Video kabı istenirse yalnızca sesli bir kap.
    let i = info(&run(&src, Mp4).unwrap().files[0]);
    assert_eq!(i.video, None);
    assert_eq!(i.audio, ["aac"]);
    assert!(files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")));
}

#[test]
fn progress_is_monotonic_and_ends_at_one() {
    ffmpeg();
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "long.mkv");
    let seen = Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| seen.lock().unwrap().push(p);
    convert(
        &src,
        Webm,
        &Options::default(),
        &Control::new(&cancel, &progress),
    )
    .unwrap();
    let seen = seen.into_inner().unwrap();
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(seen.last(), Some(&1.0));
    // Kodlama sırasında ara değerler gelir.
    assert!(seen.iter().any(|p| *p > 0.2 && *p < 0.9), "{seen:?}");
}

#[test]
fn cancel_midway_leaves_nothing() {
    ffmpeg();
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "long.mkv");
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.2 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let t = Instant::now();
    let r = convert(
        &src,
        Webm,
        &Options::default(),
        &Control::new(&cancel, &progress),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert!(t.elapsed().as_secs() < 20);
    assert_eq!(files_in(d.path()), ["long.mkv"]);
}

#[test]
fn writes_into_out_dir() {
    let d = tempfile::tempdir().unwrap();
    let srcdir = d.path().join("kaynak");
    let outdir = d.path().join("cikti");
    fs::create_dir(&srcdir).unwrap();
    fs::create_dir(&outdir).unwrap();
    let src = fixture(&srcdir, "clip.mp4");
    ffmpeg();
    let cancel = AtomicBool::new(false);
    let opts = Options {
        out_dir: Some(outdir.clone()),
        ..Options::default()
    };
    for to in [Mkv, Gif, Mp3] {
        let out = convert(&src, to, &opts, &Control::new(&cancel, &|_| {})).unwrap();
        assert_eq!(out.files[0].parent(), Some(outdir.as_path()));
    }
    assert_eq!(files_in(&srcdir), ["clip.mp4"]);
    assert_eq!(files_in(&outdir), ["clip.gif", "clip.mkv", "clip.mp3"]);
}

#[test]
fn never_overwrites() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.mp4");
    fs::write(d.path().join("clip.mkv"), b"eski").unwrap();
    let out = run(&src, Mkv).unwrap();
    assert_eq!(out.files[0], d.path().join("clip (1).mkv"));
    assert_eq!(fs::read(d.path().join("clip.mkv")).unwrap(), b"eski");
    // Kaynak değişmez.
    assert_eq!(
        fs::read(&src).unwrap(),
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.mp4")).unwrap()
    );
}

fn run_keeping_metadata(src: &Path, to: Format) -> Result<Output, ConvertError> {
    ffmpeg();
    let cancel = AtomicBool::new(false);
    let opts = Options {
        keep_metadata: true,
        ..Options::default()
    };
    convert(src, to, &opts, &Control::new(&cancel, &|_| {}))
}

/// Telefon videosunun konumu, cihazı ve çekim tarihi varsayılanda hiçbir çıktıya taşınmaz;
/// gelişmiş modda istenirse taşınır.
#[test]
fn video_metadata_is_removed_unless_asked() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("telefon.mov");
    let mut c = Command::new(ffmpeg());
    c.args([
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
    ])
    .arg(format!("{TESTSRC}:d=1"))
    .args(["-f", "lavfi", "-i"])
    .arg(format!("{SINE}:duration=1"))
    .args([
        "-c:v",
        "mpeg4",
        "-c:a",
        "pcm_s16le",
        "-metadata",
        "location=+41.0082+028.9784/",
        "-metadata",
        "com.android.model=GIZLI-MODEL",
        "-metadata",
        "creation_time=2026-12-07T08:55:11Z",
        // Android'in yazdığı gibi serbest anahtarlar (com.android.*) için.
        "-movflags",
        "use_metadata_tags",
    ]);
    let mut out = std::ffi::OsString::from("file:");
    out.push(&src);
    assert!(c.arg(out).status().unwrap().success());
    let dump = info(&src).dump;
    assert!(
        dump.contains("41.0082") && dump.contains("GIZLI-MODEL"),
        "{dump}"
    );

    for to in [Mkv, Webm, Mp4, Mp3, M4a] {
        if to == Mp4 && !h264() {
            assert_eq!(run(&src, to), Err(ConvertError::NeedsH264));
            atlandi!(kismi, "meta veri → MP4");
            continue;
        }
        let plain = run(&src, to).unwrap().files.remove(0);
        let dump = info(&plain).dump;
        assert!(!dump.contains("41.0082"), "{to:?}: {dump}");
        assert!(!dump.contains("GIZLI-MODEL"), "{to:?}");
        assert!(!dump.contains("2026-12-07"), "{to:?}");
        fs::remove_file(&plain).unwrap();
    }
    for to in [Mkv, Webm] {
        let kept = run_keeping_metadata(&src, to).unwrap().files.remove(0);
        let dump = info(&kept).dump;
        assert!(dump.contains("41.0082"), "{to:?}: {dump}");
        assert!(dump.contains("GIZLI-MODEL"), "{to:?}");
        fs::remove_file(&kept).unwrap();
    }
}

/// Akış düzeyindeki kişisel etiketler (akış başlığı, kaynak `handler_name`, zaman kodu) ve genel
/// başlık varsayılanda hiçbir çıktıya geçmez: hem akış kopyasında (MKV) hem yeniden kodlamada (WebM,
/// M4A, MP3). Dil gibi oynatma için gereken alan kalır; kapsayıcının kendi ürettiği teknik alanlar
/// (`encoder`, `vendor_id`, varsayılan handler adı) bu denetimin dışındadır. Denetim hem ffmpeg
/// dökümünden hem ham baytlardan (ayrıştırıcıdan bağımsız) yapılır.
#[test]
fn video_stream_tags_are_removed_unless_asked() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("kamera.mov");
    let mut c = Command::new(ffmpeg());
    c.args([
        "-hide_banner",
        "-nostdin",
        "-v",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
    ])
    .arg(format!("{TESTSRC}:d=1"))
    .args(["-f", "lavfi", "-i"])
    .arg(format!("{SINE}:duration=1"))
    .args([
        "-map",
        "0:v",
        "-map",
        "1:a",
        "-c:v",
        "mpeg4",
        "-c:a",
        "aac",
        "-metadata",
        "title=GIZLI-GENEL-BASLIK",
        "-metadata:s:v:0",
        "title=GIZLI-AKIS-BASLIGI",
        "-metadata:s:v:0",
        "handler_name=GIZLI-HANDLER-V",
        "-metadata:s:a:0",
        "handler_name=GIZLI-HANDLER-A",
        "-metadata:s:a:0",
        "language=tur",
        "-timecode",
        "12:34:56:07",
    ]);
    let mut out = std::ffi::OsString::from("file:");
    out.push(&src);
    assert!(c.arg(out).status().unwrap().success());
    let personal = [
        "GIZLI-GENEL-BASLIK",
        "GIZLI-AKIS-BASLIGI",
        "GIZLI-HANDLER-V",
        "GIZLI-HANDLER-A",
        "12:34:56",
    ];
    let dump = info(&src).dump;
    for m in personal {
        assert!(dump.contains(m), "kaynakta {m} yok: {dump}");
    }
    let before = fs::read(&src).unwrap();

    for to in [Mkv, Webm, M4a, Mp3] {
        let plain = run(&src, to).unwrap().files.remove(0);
        let i = info(&plain);
        let bytes = fs::read(&plain).unwrap();
        for m in personal {
            assert!(
                !i.dump.contains(m),
                "{to:?}: varsayılanda {m} kaldı\n{}",
                i.dump
            );
            assert!(
                !bytes.windows(m.len()).any(|w| w == m.as_bytes()),
                "{to:?}: varsayılanda {m} dosyada"
            );
        }
        if matches!(to, Mkv | Webm | M4a) {
            assert!(
                i.dump.contains("(tur)"),
                "{to:?}: ses dili kayboldu\n{}",
                i.dump
            );
        }
        if matches!(to, Mkv | Webm) {
            assert_eq!(i.frames, info(&src).frames, "{to:?}: kare sayısı");
        }
        fs::remove_file(&plain).unwrap();
    }
    for to in [Mkv, Webm] {
        let kept = run_keeping_metadata(&src, to).unwrap().files.remove(0);
        let dump = info(&kept).dump;
        for m in [
            "GIZLI-GENEL-BASLIK",
            "GIZLI-AKIS-BASLIGI",
            "GIZLI-HANDLER-A",
        ] {
            assert!(dump.contains(m), "{to:?}: koruma açıkken {m} yok\n{dump}");
        }
        fs::remove_file(&kept).unwrap();
    }
    assert_eq!(fs::read(&src).unwrap(), before, "kaynak değişti");
}

/// Telefon videoları çoğu zaman değişken kare hızlıdır (ışığa göre 6–20 fps). Kodlayıcının
/// zaman tabanı kaynağın tahmini kare hızına yuvarlanırsa hızlı bölümün kareleri düşer: gerçek
/// bir WhatsApp videosu WebM'e çevrilince 100 kareden 91'i kalıyordu. Kare aralığı burada
/// 100 ms'den 50 ms'ye düzgünce kısalır; yeniden kodlayan her hedefte 100 kare de kalmalı.
#[test]
fn variable_frame_rate_keeps_every_frame() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("vfr.mp4");
    lavfi(
        &src,
        4.0,
        "testsrc2=s=160x120:r=25,settb=1/60000,setpts=(0.1*N-0.00025*N*N)/TB",
        None,
        &[
            "-fps_mode",
            "vfr",
            "-c:v",
            "mpeg4",
            "-enc_time_base:v",
            "1/60000",
            "-video_track_timescale",
            "90000",
        ],
    );
    assert_eq!(info(&src).frames, 100);
    let mut targets = vec![Webm, Gif];
    if h264() {
        targets.push(Mov);
    } else {
        atlandi!(kismi, "MOV değişken kare hızı sınaması");
    }
    for to in targets {
        let out = run(&src, to).unwrap();
        let i = info(&out.files[0]);
        assert_eq!(i.frames, 100, "{to:?}");
        assert!(close(i.duration, 7.5, 0.2), "{to:?}: {}", i.duration);
        fs::remove_file(&out.files[0]).unwrap();
    }
}

/// MP4'ün video izinden okunan zamanlar (sn): gösterim sırasındaki kare zamanları, düzenleme
/// listesindeki gösterim sonu ve çözme sırasındaki aralıkların (stts) toplamı.
#[cfg(target_os = "linux")]
fn mp4_times(path: &Path) -> (Vec<f64>, f64, f64) {
    fn u32_at(b: &[u8], i: usize) -> u32 {
        u32::from_be_bytes(b[i..i + 4].try_into().unwrap())
    }
    fn find<'a>(mut b: &'a [u8], path: &[&str]) -> &'a [u8] {
        let Some((name, rest)) = path.split_first() else {
            return b;
        };
        while b.len() >= 8 {
            let n = u32_at(b, 0) as usize;
            if &b[4..8] == name.as_bytes() {
                return find(&b[8..n], rest);
            }
            b = &b[n..];
        }
        panic!("{name} kutusu yok");
    }
    // Sürüm 0 kutular: test dosyaları kısa. Tek iz: ses yok.
    let file = fs::read(path).unwrap();
    let moov = find(&file, &["moov"]);
    let scale = f64::from(u32_at(find(moov, &["mvhd"]), 12));
    let trak = find(moov, &["trak"]);
    let elst = find(trak, &["edts", "elst"]);
    assert_eq!((elst[0], u32_at(elst, 4)), (0, 1));
    let (end, media_time) = (f64::from(u32_at(elst, 8)) / scale, u32_at(elst, 12));
    let media = f64::from(u32_at(find(trak, &["mdia", "mdhd"]), 12));
    let stbl = find(trak, &["mdia", "minf", "stbl"]);
    let runs = |name: &str| -> Vec<u32> {
        let b = find(stbl, &[name]);
        (0..u32_at(b, 4) as usize)
            .flat_map(|i| vec![u32_at(b, 12 + 8 * i); u32_at(b, 8 + 8 * i) as usize])
            .collect()
    };
    let (mut dts, mut pts) = (0u32, Vec::new());
    for (step, offset) in runs("stts").into_iter().zip(runs("ctts")) {
        pts.push(f64::from(dts + offset - media_time) / media);
        dts += step;
    }
    pts.sort_by(f64::total_cmp);
    (pts, end, f64::from(dts) / media)
}

/// Donanım kodlayıcıları B-kare kullanır (NVENC `bf`). Değişken kare hızında her kare, sırası,
/// zamanı ve son karenin gösterim süresi kaynaktaki gibi kalmalı (DSK-003/004).
///
/// Gösterim sonu düzenleme listesinden okunur. Çözme sırasındaki aralıkların toplamı (ffprobe'un
/// akış süresi) B-kareli değişken hızda daha kısadır; kare kaybı değildir. Gerçek GPU yok: test
/// çifti `h264_nvenc` yerine B-kareli MPEG-4 kodlar, bütün öteki seçenekler motorundur.
#[cfg(all(target_os = "linux", debug_assertions))]
#[test]
fn b_frames_keep_variable_frame_times_order_and_the_last_frame() {
    use pf_convert::{convert_with_gpu, Gpu, GpuApi, HwVideo};
    use std::os::unix::fs::PermissionsExt;
    const ME: &str = "b_frames_keep_variable_frame_times_order_and_the_last_frame";
    const CODE: &str = "geq=lum='if(mod(floor(N/pow(2,floor(X/32))),2),235,16)':cb=128:cr=128";
    // 60 fps, 12 fps ve 33 fps bölümleri; 120 kare, son kare 5,170 sn'de.
    const TIMES: &str = "if(lt(N,40),N*17,if(lt(N,80),680+(N-40)*83,4000+(N-80)*30))";
    let time = |n: u32| match n {
        0..=39 => n * 17,
        40..=79 => 680 + (n - 40) * 83,
        _ => 4000 + (n - 80) * 30,
    };
    if std::env::var_os("PF_REAL").is_none() {
        let runtime = tempfile::tempdir().unwrap();
        let script = runtime.path().join("ffmpeg");
        fs::write(
            &script,
            r#"#!/bin/sh
case " $* " in *" h264_nvenc "*) ;; *) exec "$PF_REAL" "$@" ;; esac
n=$#
while [ "$n" -gt 0 ]; do
  a=$1; shift; n=$((n-1))
  case "$a" in
    -profile:*|-preset:*|-rc:*|-cq:*|-surfaces:*) shift; n=$((n-1)) ;;
    h264_nvenc) set -- "$@" mpeg4 ;;
    *) set -- "$@" "$a" ;;
  esac
done
exec "$PF_REAL" "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", ME, "--nocapture"])
            .env("PF_REAL", ffmpeg())
            .env("PF_FFMPEG", &script)
            .env("XDG_RUNTIME_DIR", runtime.path())
            .status()
            .unwrap();
        assert!(result.success());
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("vfr.mkv");
    lavfi(
        &src,
        2.0,
        &format!("color=s=256x144:r=60,{CODE},settb=1/1000,setpts='{TIMES}'"),
        None,
        &[
            "-fps_mode",
            "passthrough",
            "-enc_time_base:v",
            "1/1000",
            "-c:v",
            "ffv1",
        ],
    );
    let card = Gpu {
        api: GpuApi::Nvenc,
        name: "NVIDIA".into(),
        device: None,
    };
    let cancel = AtomicBool::new(false);
    let out = convert_with_gpu(
        &src,
        Mp4,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
        HwVideo::On,
        Some(&card),
    )
    .unwrap();
    let (pts, end, decode_span) = mp4_times(&out.files[0]);
    assert_eq!(pts.len(), 120);
    for (n, t) in (0u32..).zip(&pts) {
        let want = f64::from(time(n)) / 1000.0;
        assert!((t - want).abs() < 0.001, "kare {n}: {t} ≠ {want}");
    }
    // Kaynağın son karesi 60 fps'lik süresini (16 ya da 17 ms) korur.
    assert!((0.0155..0.0175).contains(&(end - 5.170)), "son: {end}");
    assert!(decode_span < end - 0.005, "B-kare yok: {decode_span} {end}");
    // Kimlik ve sıra: her karenin 8 blokluk ikili numarası.
    let raw = Command::new(ffmpeg())
        .args(["-v", "error", "-i"])
        .arg(&out.files[0])
        .args(["-fps_mode", "passthrough", "-vf"])
        .arg("scale=8:1:flags=area,format=gray")
        .args(["-f", "rawvideo", "-"])
        .output()
        .unwrap()
        .stdout;
    let seen: Vec<u32> = raw
        .chunks(8)
        .map(|c| (0..8).map(|i| u32::from(c[i] > 127) << i).sum())
        .collect();
    assert_eq!(seen, (0..120).collect::<Vec<u32>>());
}

#[test]
fn damaged_video_fails_and_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let good =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.mp4")).unwrap();
    // Dizin (moov) sonda: kesik dosyada hiçbir kare bulunamaz.
    let cut = d.path().join("kesik.mp4");
    fs::write(&cut, &good[..4096]).unwrap();
    for to in [Mkv, Webm, Gif, Mp3, M4a] {
        let r = run(&cut, to);
        assert!(r.is_err(), "{to:?}: {r:?}");
        assert_eq!(r, Err(ConvertError::Decode), "{to:?}");
    }
    // Başlığı sağlam, gerisi çöp.
    let mut junk = good[..64].to_vec();
    junk.extend((0..20000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8));
    let junk_path = d.path().join("cop.mp4");
    fs::write(&junk_path, &junk).unwrap();
    for to in [Mkv, Gif, Mp3] {
        assert!(run(&junk_path, to).is_err(), "{to:?}");
    }
    assert_eq!(files_in(d.path()), ["cop.mp4", "kesik.mp4"]);

    // Yarısı kesik MKV: çözülebilen kısım dönüştürülebilir; olursa çıktı sağlamdır.
    let mkv =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.mkv")).unwrap();
    let half = d.path().join("yarim.mkv");
    fs::write(&half, &mkv[..mkv.len() / 2]).unwrap();
    for to in [Mp4, Webm, Mp3] {
        match run(&half, to) {
            Ok(o) => {
                info(&o.files[0]);
            }
            // Kopya denemesi bozulursa kodlamaya döner; bileşensiz bu `needsH264`dür.
            Err(ConvertError::NeedsH264) if to == Mp4 && !h264() => {
                atlandi!(kismi, "yarım MKV → MP4 kodlama yedeği");
            }
            Err(e) => assert_eq!(e, ConvertError::Decode, "{to:?}"),
        }
    }
    assert!(files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")));
}

#[test]
fn file_name_starting_with_dash() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("-y -i.mp4");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.mp4"),
        &src,
    )
    .unwrap();
    // Göreli yol da (çalışma klasörüne göre) `-` ile başlar.
    let out = run(&src, Mkv).unwrap();
    assert_eq!(out.files[0], d.path().join("-y -i.mkv"));
    assert_eq!(info(&out.files[0]).video.as_deref(), Some("h264"));
    let out = run(&src, Gif).unwrap();
    assert_eq!(out.files[0], d.path().join("-y -i.gif"));
    assert_eq!(files_in(d.path()), ["-y -i.gif", "-y -i.mkv", "-y -i.mp4"]);
}

// --- İsteğe bağlı H.264 bileşeni (OpenH264; `docs/OPENH264-ARCHITECTURE.md` §3.4) ---------

/// Bileşensiz: H.264 CPU kodlaması gereken her rota `needsH264` verir, kaynağa dokunmaz, geçici
/// ya da yarım dosya bırakmaz. H.264 kodlaması gerekmeyen rotalar (VP9, GIF, MPEG-4, ses,
/// M4A, akış kopyası) bileşensiz çalışır.
#[cfg(not(windows))]
#[test]
fn h264_routes_need_the_component_and_others_do_not() {
    let d = tempfile::tempdir().unwrap();
    let webm = fixture(d.path(), "clip.webm");
    let avi = fixture(d.path(), "clip.avi");
    let mp4 = fixture(d.path(), "clip.mp4");
    let mpeg4_mkv = chaptered_mkv(d.path(), "mpeg4", ["a", "b"]);
    let hdr = hdr_patches(d.path(), "pq.mkv", "smpte2084", "ffv1", 1);
    let originals: Vec<(PathBuf, Vec<u8>)> = [&webm, &avi, &mp4, &mpeg4_mkv, &hdr]
        .iter()
        .map(|p| (p.to_path_buf(), fs::read(p).unwrap()))
        .collect();
    let before = files_in(d.path());
    for (src, to) in [
        (&webm, Mp4),
        (&webm, Mov),
        (&avi, Mp4),
        (&avi, Mov),
        (&mpeg4_mkv, Mp4),
        (&mpeg4_mkv, Mov),
        (&hdr, Mp4),
        (&hdr, Mov),
    ] {
        let r = run_without_h264(src, to);
        assert_eq!(
            r,
            Err(ConvertError::NeedsH264),
            "{} → {to:?}",
            src.display()
        );
        assert_eq!(r.unwrap_err().code(), "needsH264");
        assert_eq!(files_in(d.path()), before, "{} → {to:?}", src.display());
    }
    // Başka bir çıktı klasörüne de hiçbir şey yazılmaz.
    let out = tempfile::tempdir().unwrap();
    let opts = Options {
        out_dir: Some(out.path().to_path_buf()),
        ..Options::default()
    };
    let cancel = AtomicBool::new(false);
    assert_eq!(
        convert(&webm, Mp4, &opts, &Control::new(&cancel, &|_| {})),
        Err(ConvertError::NeedsH264)
    );
    assert!(files_in(out.path()).is_empty());

    for (src, to, video) in [
        (&mp4, Webm, Some("vp9")),
        (&mp4, Gif, Some("gif")),
        (&mp4, Avi, Some("mpeg4")),
        (&mp4, Mp3, None),
        (&mp4, M4a, None),
        (&mp4, Mkv, Some("h264")),
        (&webm, Mkv, Some("vp9")),
        (&avi, Mkv, Some("mpeg4")),
    ] {
        let o = run_without_h264(src, to)
            .unwrap_or_else(|e| panic!("{} → {to:?}: {e:?}", src.display()));
        assert_eq!(info(&o.files[0]).video.as_deref(), video, "{to:?}");
        fs::remove_file(&o.files[0]).unwrap();
    }
    // H.264 kaynağın MKV'ye kopyası kaynakla bit bit aynı (kodlama yok).
    let o = run_without_h264(&mp4, Mkv).unwrap();
    assert_eq!(packet_md5(&mp4, "0:v"), packet_md5(&o.files[0], "0:v"));
    fs::remove_file(&o.files[0]).unwrap();
    // Küçük resimler (kare çıkarma) bileşen istemez.
    assert!(pf_convert::thumbnail(&webm).is_some());
    for (p, b) in originals {
        assert!(fs::read(&p).unwrap() == b, "{} değişti", p.display());
    }
    assert_eq!(files_in(d.path()), before);
}

/// Bileşenle: MP4 çıktısı H.264 High, her kare var, süre kaynağınki.
#[test]
fn h264_component_encodes_high_profile_with_every_frame() {
    if !h264() {
        atlandi!(tam, "bileşenle H.264 High kodlaması");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.webm");
    let frames = info(&src).frames;
    assert!(frames > 0);
    for to in [Mp4, Mov] {
        let out = run(&src, to).unwrap_or_else(|e| panic!("{to:?}: {e:?}"));
        let i = info(&out.files[0]);
        assert_eq!(i.video.as_deref(), Some("h264"), "{to:?}\n{}", i.dump);
        assert!(i.dump.contains("(High)"), "{to:?}\n{}", i.dump);
        assert_eq!(i.frames, frames, "{to:?}");
        assert!(close(i.duration, 2.0, 0.1), "{to:?}: {}", i.duration);
    }
    assert!(files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")));
}

/// Bileşenin dosya tanıtıcısı ve `PF_OPENH264_FD` yalnızca libopenh264 kullanan ffmpeg
/// çağrısına gider; çözümleme, GIF, VP9, MPEG-4, ses, kopya ve küçük resim çağrılarına gitmez.
/// Bileşensiz H.264 rotasında libopenh264'lü bir ffmpeg hiç başlatılmaz.
///
/// Sınanan ffmpeg'in önüne her çağrıyı günlüğe yazan bir kabuk betiği konur (gerçek ffmpeg'i
/// `exec` eder). `PF_FFMPEG` süreç geneli olduğundan test kendini ayrı süreçte çalıştırır.
#[cfg(all(target_os = "linux", debug_assertions))]
#[test]
fn h264_component_fd_goes_only_to_libopenh264_calls() {
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("PF_FD_TEST_LOG").is_none() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("ffmpeg");
        let log = d.path().join("cagrilar.log");
        fs::write(
            &script,
            r#"#!/bin/sh
case " $* " in *" libopenh264 "*) h=1 ;; *) h=0 ;; esac
m=0
for f in /proc/$$/fd/*; do
  case "$(readlink "$f")" in /memfd:pf-openh264*) m=1 ;; esac
done
echo "h264=$h env=${PF_OPENH264_FD-yok} memfd=$m" >> "$PF_FD_TEST_LOG"
exec "$PF_FD_TEST_REAL" "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "h264_component_fd_goes_only_to_libopenh264_calls",
                "--test-threads=1",
                "--nocapture",
            ])
            .env("PF_FD_TEST_LOG", &log)
            .env("PF_FD_TEST_REAL", ffmpeg())
            .env("PF_FFMPEG", &script)
            // Dışarıdan gelen bir değer çocuklara sızmamalı (yalnızca bizimki gider).
            .env("PF_OPENH264_FD", "0")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{stderr}"
        );
        // Alt sürecin atlama iletisi görünür kalsın.
        for l in stderr.lines().filter(|l| l.starts_with("ATLANDI")) {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "{l}");
        }
        return;
    }
    let log = PathBuf::from(std::env::var_os("PF_FD_TEST_LOG").unwrap());
    let calls = || -> Vec<String> {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    };
    let d = tempfile::tempdir().unwrap();
    let webm = fixture(d.path(), "clip.webm");
    let mp4 = fixture(d.path(), "clip.mp4");

    // Bileşensiz H.264 rotası: yalnızca çözümleme çağrısı; libopenh264'lü çağrı yok.
    assert_eq!(run_without_h264(&webm, Mp4), Err(ConvertError::NeedsH264));
    let c = calls();
    assert!(!c.is_empty());
    assert!(c.iter().all(|l| l == "h264=0 env=yok memfd=0"), "{c:?}");
    fs::remove_file(&log).unwrap();

    let Some(codec) = codec() else {
        atlandi!(
            kismi,
            "bileşen tanıtıcısının yalnızca libopenh264'e gitmesi"
        );
        return;
    };
    // Bileşen yüklüyken (memfd bu süreçte açık) H.264'süz çağrılar.
    let opts = with_h264();
    let cancel = AtomicBool::new(false);
    for (src, to) in [
        (&mp4, Webm),
        (&mp4, Gif),
        (&mp4, Avi),
        (&mp4, Mp3),
        (&mp4, M4a),
        (&mp4, Mkv),
    ] {
        convert(src, to, &opts, &Control::new(&cancel, &|_| {}))
            .unwrap_or_else(|e| panic!("{to:?}: {e:?}"));
    }
    assert!(pf_convert::thumbnail(&mp4).is_some());
    let c = calls();
    assert!(c.len() >= 8, "{c:?}");
    assert!(c.iter().all(|l| l == "h264=0 env=yok memfd=0"), "{c:?}");
    fs::remove_file(&log).unwrap();

    // H.264 kodlaması: çözümleme çağrısına gitmez, kodlama çağrısına gider.
    let out = convert(&webm, Mp4, &opts, &Control::new(&cancel, &|_| {})).unwrap();
    // (Günlük, testin kendi ffmpeg çağrısından (`info`) önce okunur.)
    let c = calls();
    assert_eq!(info(&out.files[0]).video.as_deref(), Some("h264"));
    let fd = std::os::fd::AsRawFd::as_raw_fd(&std::os::fd::AsFd::as_fd(&*codec));
    assert!(
        c.iter().any(|l| *l == format!("h264=1 env={fd} memfd=1")),
        "{c:?}"
    );
    assert!(
        c.iter()
            .all(|l| l == "h264=0 env=yok memfd=0" || *l == format!("h264=1 env={fd} memfd=1")),
        "{c:?}"
    );
}

/// `PF_FFMPEG` var olmayan bir dosyayı gösterirken: `missingComponent`, arkada dosya yok.
/// Ortam değişkeni süreç geneli olduğundan test kendini ayrı bir süreçte çalıştırır.
#[test]
fn missing_ffmpeg_gives_missing_component() {
    if std::env::var_os("PF_VIDEO_TEST_CHILD").is_some() {
        let d = tempfile::tempdir().unwrap();
        let src = fixture(d.path(), "clip.mp4");
        let cancel = AtomicBool::new(false);
        for to in [Mkv, Gif, Mp3] {
            let r = convert(
                &src,
                to,
                &Options::default(),
                &Control::new(&cancel, &|_| {}),
            );
            assert_eq!(r, Err(ConvertError::MissingComponent));
        }
        let w = d.path().join("a.wav");
        wav(&w);
        let r = convert(
            &w,
            M4a,
            &Options::default(),
            &Control::new(&cancel, &|_| {}),
        );
        assert_eq!(r, Err(ConvertError::MissingComponent));
        assert_eq!(r.unwrap_err().code(), "missingComponent");
        // Ses dosyalarının ffmpeg'siz yolları çalışmaya devam eder.
        convert(
            &w,
            Mp3,
            &Options::default(),
            &Control::new(&cancel, &|_| {}),
        )
        .unwrap();
        assert_eq!(files_in(d.path()), ["a.mp3", "a.wav", "clip.mp4"]);
        return;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "missing_ffmpeg_gives_missing_component",
            "--test-threads=1",
        ])
        .env("PF_VIDEO_TEST_CHILD", "1")
        .env("PF_FFMPEG", "/yok/boyle/bir/ffmpeg")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// --- Kodlayıcı ayar testleri (H.264/VP9; `video/settings.rs`) ---------------------------
//
// Ayarların bit akışına gerçekten yansıdığı dışarıdan, ffmpeg'in `trace_headers` süzgeciyle
// (başlık sözdizimi dökümü) denetlenir: profil, entropi kodlaması, dilim QP'leri, anahtar
// kareler. Beklenen değerler `settings.rs`'teki sabitlerle aynı tutulmalı.

/// `settings.rs`: `H264_OPTIONS` içindeki QP alt ve üst sınırı.
const H264_QP_MIN: i64 = 24;
#[cfg(not(windows))]
const H264_QP_MAX: i64 = 30;

/// Video akışının başlık sözdizimi öğeleri, sırayla: (ad, değer).
fn headers(path: &Path) -> Vec<(String, i64)> {
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(path);
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(&arg)
        .args([
            "-map",
            "0:v",
            "-c",
            "copy",
            "-bsf:v",
            "trace_headers",
            "-f",
            "null",
            "-",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Satır biçimi: `[trace_headers @ 0x…] <bit> <ad> [<bitler>] = <değer>`
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter_map(|l| {
            let rest = l.split_once("[trace_headers")?.1.split_once(']')?.1;
            let t: Vec<&str> = rest.split_whitespace().collect();
            let v = t.last()?.parse().ok()?;
            (t.len() >= 4 && t[t.len() - 2] == "=").then(|| (t[1].to_string(), v))
        })
        .collect()
}

fn values(h: &[(String, i64)], name: &str) -> Vec<i64> {
    h.iter()
        .filter(|(k, _)| k == name)
        .map(|(_, v)| *v)
        .collect()
}

/// `testsrc2` deseninden (`extra`: ek süzgeç, ör. gürültü) MPEG-4 Part 2 AVI; H.264'e
/// kopyalanamaz, kodlanmak zorunda.
fn synthetic_avi(dir: &Path, name: &str, size: &str, extra: &str, secs: u32) -> PathBuf {
    let p = dir.join(name);
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(&p);
    let out = Command::new(ffmpeg())
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(format!("testsrc2=s={size}:r=25:d={secs}{extra}"))
        .args(["-c:v", "mpeg4", "-q:v", "2", "-f", "avi"])
        .arg(&arg)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    p
}

/// Dilim QP'leri (her dilimin başlığından).
fn slice_qps(h: &[(String, i64)]) -> Vec<i64> {
    let init = 26 + values(h, "pic_init_qp_minus26")[0];
    values(h, "slice_qp_delta")
        .iter()
        .map(|d| init + d)
        .collect()
}

#[test]
fn h264_high_profile_qp_floor_and_4s_keyframes() {
    if !h264() {
        atlandi!(tam, "H.264 ayar testi");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    // Kolay içerik (160×120, 10 sn, 25 kare/sn): bit hızı hedefin çok altında, her kare QP alt
    // sınırında. Anahtar kareler 0, 100, 200. karelerde (4 sn).
    let src = synthetic_avi(d.path(), "kolay.avi", "160x120", "", 10);
    // (MKV, MPEG-4 Part 2'yi kodlamadan taşır.)
    for to in [Mp4, Mov] {
        let out = run(&src, to).unwrap();
        let h = headers(&out.files[0]);
        // High profil (CABAC): OpenH264'ün varsayılanı Constrained Baseline'dır.
        // Başlık akış içinde yinelenebilir (Windows'un kodlayıcısı): hepsi aynı olmalı.
        let one = |k| {
            let mut v = values(&h, k);
            if cfg!(windows) {
                v.dedup();
            }
            v
        };
        assert_eq!(one("profile_idc"), [100], "{to:?}");
        assert_eq!(one("entropy_coding_mode_flag"), [1], "{to:?}");
        let mut qps = slice_qps(&h);
        assert_eq!(qps.len(), 250, "{to:?}: kare atlanmamalı");
        // QP sınırları libopenh264'ün ayarıdır.
        if !cfg!(windows) {
            qps.dedup();
            assert_eq!(qps, [H264_QP_MIN], "{to:?}");
        }
        // IDR (NAL türü 5) her 4 sn'de bir.
        let idr = values(&h, "nal_unit_type")
            .iter()
            .filter(|&&t| t == 5)
            .count();
        assert_eq!(idr, 3, "{to:?}");
    }
}

#[cfg(not(windows))]
#[test]
fn h264_qp_ceiling_bounds_hard_content() {
    if !h264() {
        atlandi!(tam, "H.264 ayar testi");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    // Her karede yeni gürültü: QP 24'te ~8 Mb/s isterdi, hedef 0,5 Mb/s. Hız denetimi QP'yi
    // yükseltir ama üst sınırı aşmaz; kare atlamaz.
    let src = synthetic_avi(d.path(), "zor.avi", "320x240", ",noise=alls=60:allf=t+u", 4);
    let out = run(&src, Mp4).unwrap();
    let qps = slice_qps(&headers(&out.files[0]));
    assert_eq!(qps.len(), 100);
    assert!(
        qps.iter().all(|q| (H264_QP_MIN..=H264_QP_MAX).contains(q)),
        "{qps:?}"
    );
    let at_max = qps.iter().filter(|&&q| q == H264_QP_MAX).count();
    assert!(at_max >= 90, "{qps:?}");
}

#[test]
fn vp9_keyframes_every_4s_and_every_frame_shown() {
    let d = tempfile::tempdir().unwrap();
    // 32 sn, 30 kare/sn: anahtar kareler 0, 120, …, 840. karelerde.
    let src = fixture(d.path(), "long.mkv");
    let out = run(&src, Webm).unwrap();
    let h = headers(&out.files[0]);
    let keys = values(&h, "frame_type").iter().filter(|&&t| t == 0).count();
    assert_eq!(keys, 8);
    // Gösterilmeyen (alt-ref) kare yok: `lag-in-frames 0` ile ön bellek tutulmaz. Kipin
    // (`deadline realtime`) kendisi başlıklardan ayırt edilemiyor; `settings.rs` birim testi.
    let shown = values(&h, "show_frame");
    assert_eq!(shown.len(), 960);
    assert!(shown.iter().all(|&v| v == 1));
}

// ---------------------------------------------------------------------------------------
// HDR: kodlarken SDR BT.709'a ton eşleme (PQ, HLG, Dolby Vision 8.x); profil 5 reddedilir;
// kopyada HDR olduğu gibi kalır. Test dosyaları sınanan ffmpeg'le küçük desenlerden üretilir.
// ---------------------------------------------------------------------------------------

/// Altı 32×32 yama: beyaz, %50 gri, siyah, kırmızı, yeşil, mavi (SDR BT.709 renkleri).
const PATCHES: &str = "color=c=white:s=32x32:r=25:d={d}[a];color=c=0x808080:s=32x32:r=25:d={d}[b];\
color=c=black:s=32x32:r=25:d={d}[c];color=c=red:s=32x32:r=25:d={d}[e];\
color=c=0x00ff00:s=32x32:r=25:d={d}[f];color=c=blue:s=32x32:r=25:d={d}[g];\
[a][b][c][e][f][g]hstack=inputs=6[out0]";

/// Yama desenini HDR'ye çevirip yazar: SDR beyazı 203 nit (BT.2408), BT.2020 kabı, 10 bit.
/// `trc`: `smpte2084` ya da `arib-std-b67`; `codec`: `ffv1` (MKV) ya da `prores_ks` (MOV).
fn hdr_patches(dir: &Path, name: &str, trc: &str, codec: &str, secs: u32) -> PathBuf {
    let p = dir.join(name);
    let (pix, fmt) = if codec == "ffv1" {
        ("yuv420p10le", "matroska")
    } else {
        ("yuv422p10le", "mov")
    };
    let mut out = std::ffi::OsString::from("file:");
    out.push(&p);
    let o = Command::new(ffmpeg())
        .args([
            "-hide_banner",
            "-nostdin",
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg(PATCHES.replace("{d}", &secs.to_string()))
        .arg("-vf")
        .arg(format!(
            "scale=in_range=pc:in_transfer=bt709:in_primaries=bt709:in_color_matrix=bt709:\
             out_color_matrix=bt2020nc:out_primaries=bt2020:out_transfer={trc}:out_range=tv,\
             format={pix}"
        ))
        .args(["-c:v", codec, "-fflags", "+bitexact", "-f", fmt])
        .arg(out)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    p
}

/// Çıktının ortadaki karesinden her yamanın ortasındaki RGB (BT.709 olarak okunur).
fn patch_colors(path: &Path) -> Vec<[u8; 3]> {
    let i = info(path);
    let (w, h) = (i.width as usize, i.height as usize);
    let mut arg = std::ffi::OsString::from("file:");
    arg.push(path);
    // GIF zaten RGB; videolar BT.709, sınırlı aralık olarak okunur.
    let read = if path.extension().is_some_and(|e| e == "gif") {
        "select=eq(n\\,10),format=rgb24"
    } else {
        "select=eq(n\\,10),scale=in_color_matrix=bt709:in_range=tv,format=rgb24"
    };
    let o = Command::new(ffmpeg())
        .args(["-hide_banner", "-nostdin", "-v", "error", "-i"])
        .arg(&arg)
        .args(["-vf", read, "-frames:v", "1", "-f", "rawvideo", "pipe:1"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.stdout.len(), w * h * 3, "{}", path.display());
    (0..6)
        .map(|k| {
            let at = ((h / 2) * w + w * (1 + 2 * k) / 12) * 3;
            [o.stdout[at], o.stdout[at + 1], o.stdout[at + 2]]
        })
        .collect()
}

/// Ton eşlenmiş desen: griler nötr ve sıralı, renkler BT.709'da doygun (yalnızca etiketi
/// değiştirilmiş ya da BT.2020 renkleri dönüştürülmemiş bir çıktıda kırmızının yeşili
/// %60'a, mavinin kırmızısı %50'ye çıkar).
fn assert_tone_mapped(c: &[[u8; 3]], ctx: &str) {
    let f = |k: usize, ch: usize| f32::from(c[k][ch]);
    for k in 0..3 {
        let spread = c[k].iter().max().unwrap() - c[k].iter().min().unwrap();
        assert!(spread <= 8, "{ctx}: gri yama {k} renkli: {c:?}");
    }
    assert!(f(0, 1) >= 120.0, "{ctx}: beyaz karanlık: {c:?}");
    assert!(
        f(1, 1) >= 50.0 && f(1, 1) + 30.0 <= f(0, 1),
        "{ctx}: gri: {c:?}"
    );
    assert!(f(2, 1) <= 30.0, "{ctx}: siyah: {c:?}");
    assert!(
        f(3, 0) >= 2.5 * f(3, 1) && f(3, 0) >= 4.0 * f(3, 2),
        "{ctx}: kırmızı: {c:?}"
    );
    assert!(
        f(4, 1) >= 1.8 * f(4, 0) && f(4, 1) >= 2.5 * f(4, 2),
        "{ctx}: yeşil: {c:?}"
    );
    assert!(
        f(5, 2) >= 3.0 * f(5, 0) && f(5, 2) >= 3.0 * f(5, 1),
        "{ctx}: mavi: {c:?}"
    );
}

/// Çıktıda HDR izi kalmamış: aktarım SDR, HDR yan verisi yok.
fn assert_sdr(i: &Info, ctx: &str) {
    for mark in [
        "smpte2084",
        "arib-std-b67",
        "bt2020",
        "Mastering",
        "Content light",
        "DOVI",
    ] {
        assert!(!i.dump.contains(mark), "{ctx}: çıktıda {mark}\n{}", i.dump);
    }
}

#[test]
fn hdr_pq_and_hlg_are_tone_mapped_for_every_target() {
    let d = tempfile::tempdir().unwrap();
    let pq = hdr_patches(d.path(), "pq.mkv", "smpte2084", "ffv1", 2);
    let hlg = hdr_patches(d.path(), "hlg.mov", "arib-std-b67", "prores_ks", 2);
    // Kaynak gerçekten HDR ve ton eşlemesiz okunduğunda renkler soluk (testin ayırt ediciliği).
    assert!(info(&pq).dump.contains("smpte2084"));
    assert!(info(&hlg).dump.contains("arib-std-b67"));
    let naive = patch_colors(&pq);
    assert!(
        f32::from(naive[3][1]) > 0.5 * f32::from(naive[3][0]),
        "{naive:?}"
    );

    for (src, from) in [(&pq, Mkv), (&hlg, Mov)] {
        for to in [Mp4, Mov, Mkv, Webm, Avi, Gif] {
            if to == from {
                continue;
            }
            let ctx = format!(
                "{} → {to:?}",
                src.file_name().unwrap_or_default().to_string_lossy()
            );
            let r = run(src, to);
            // ProRes MKV'ye kodlanmadan kopyalanır; diğer H.264 hedefleri bileşen ister.
            let needs_h264 = matches!(to, Mp4 | Mov | Mkv) && !(from == Mov && to == Mkv);
            if needs_h264 && !h264() {
                assert_eq!(r, Err(ConvertError::NeedsH264), "{ctx}");
                atlandi!(kismi, "{ctx}");
                continue;
            }
            let out = r.unwrap_or_else(|e| panic!("{ctx}: {e:?}"));
            let i = info(&out.files[0]);
            if from == Mov && to == Mkv {
                // ProRes bu kaplara kodlanmadan kopyalanır: HDR olduğu gibi kalır.
                assert!(i.dump.contains("arib-std-b67"), "{ctx}\n{}", i.dump);
                continue;
            }
            assert_sdr(&i, &ctx);
            // Windows'un H.264 kodlayıcısı 32 piksellik kenarı kabul etmez: iki katına büyür.
            let k = if cfg!(windows) && needs_h264 { 2 } else { 1 };
            assert_eq!((i.width, i.height), (192 * k, 32 * k), "{ctx}");
            assert!(close(i.duration, 2.0, 0.15), "{ctx}: {}", i.duration);
            if to != Gif {
                // Renk etiketi BT.709 (AVI renk bilgisi taşımaz).
                let line = i.dump.lines().find(|l| l.contains("Video:")).unwrap();
                assert!(to == Avi || line.contains("bt709"), "{ctx}: {line}");
            }
            assert_tone_mapped(&patch_colors(&out.files[0]), &ctx);
        }
    }
    assert!(files_in(d.path()).iter().all(|n| !n.ends_with(".tmp")));
}

#[test]
fn hdr_fixture_is_tone_mapped_and_copy_keeps_hdr() {
    let d = tempfile::tempdir().unwrap();
    // H.264 High 10, BT.2020 + PQ (x264 ile üretilmiş fikstür).
    let src = fixture(d.path(), "hdr.mp4");
    for to in [Webm, Gif, Avi] {
        let out = run(&src, to).unwrap_or_else(|e| panic!("{to:?}: {e:?}"));
        assert_sdr(&info(&out.files[0]), &format!("{to:?}"));
    }
    // Kopyada renk bilgisi korunur.
    let out = run(&src, Mkv).unwrap();
    let i = info(&out.files[0]);
    assert!(i.dump.contains("smpte2084"), "{}", i.dump);
    assert_eq!(packet_md5(&src, "v"), packet_md5(&out.files[0], "v"));
}

/// MP4'teki görsel örnek girdisine (avc1/hvc1) Dolby Vision yapılandırma kutusu ekler
/// (`dvcC`, profil 8+ için `dvvC`; RPU olmadan). ffmpeg onu akışın yan verisi olarak okur.
fn with_dovi(src: &Path, dst: &Path, profile: u8, level: u8, compat: u8) {
    fn boxes(b: &[u8], mut o: usize, end: usize) -> Vec<(usize, usize, [u8; 4])> {
        let mut v = Vec::new();
        while o + 8 <= end {
            let size = u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as usize;
            assert!(size >= 8 && o + size <= end, "kutu boyu");
            v.push((o, size, b[o + 4..o + 8].try_into().unwrap()));
            o += size;
        }
        v
    }
    let mut b = fs::read(src).unwrap();
    let top = boxes(&b, 0, b.len());
    let pos = |t: &[u8; 4]| top.iter().position(|x| &x.2 == t).unwrap();
    assert!(
        pos(b"mdat") < pos(b"moov"),
        "moov sonda olmalı (ofsetler değişmesin)"
    );
    // moov/trak/mdia/minf/stbl/stsd/<girdi>: boyları büyüyecek kutular.
    let mut chain = Vec::new();
    let (mut o, mut end) = (0, b.len());
    for name in [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
        let (bo, bs, _) = *boxes(&b, o, end).iter().find(|x| &x.2 == name).unwrap();
        chain.push(bo);
        // stsd tam kutudur ve girdi sayısı taşır.
        let skip = if name == b"stsd" { 16 } else { 8 };
        (o, end) = (bo + skip, bo + bs);
    }
    let (eo, es, _) = boxes(&b, o, end)[0];
    chain.push(eo);
    let at = boxes(&b, eo + 8 + 78, eo + es)
        .iter()
        .find(|x| matches!(&x.2, b"avcC" | b"hvcC"))
        .map(|x| x.0 + x.1)
        .unwrap();
    let mut rec = vec![
        1,
        0,
        (profile << 1) | (level >> 5),
        ((level & 0x1f) << 3) | 0b101,
        compat << 4,
    ];
    rec.resize(24, 0);
    let mut dv = (8 + rec.len() as u32).to_be_bytes().to_vec();
    dv.extend_from_slice(if profile <= 7 { b"dvcC" } else { b"dvvC" });
    dv.extend(rec);
    b.splice(at..at, dv.iter().copied());
    for c in chain {
        let s = u32::from_be_bytes(b[c..c + 4].try_into().unwrap()) + dv.len() as u32;
        b[c..c + 4].copy_from_slice(&s.to_be_bytes());
    }
    fs::write(dst, b).unwrap();
}

#[test]
fn dolby_vision_profile_5_is_rejected_8x_is_tone_mapped() {
    let d = tempfile::tempdir().unwrap();
    let base = fixture(d.path(), "hdr.mp4");
    let p5 = d.path().join("dv5.mp4");
    with_dovi(&base, &p5, 5, 6, 0);
    let p81 = d.path().join("dv81.mp4");
    with_dovi(&base, &p81, 8, 6, 1);
    fs::remove_file(&base).unwrap();
    for (f, profile) in [(&p5, "profile: 5"), (&p81, "profile: 8")] {
        let dump = info(f).dump;
        assert!(
            dump.contains("DOVI configuration record") && dump.contains(profile),
            "{dump}"
        );
    }
    // Profil 5 (IPT-PQ-c2): kodlama reddedilir, arkada dosya kalmaz; kopya serbest.
    for to in [Webm, Gif, Avi] {
        assert_eq!(run(&p5, to), Err(ConvertError::Hdr), "{to:?}");
    }
    assert_eq!(files_in(d.path()), ["dv5.mp4", "dv81.mp4"]);
    let out = run(&p5, Mkv).unwrap();
    assert!(info(&out.files[0])
        .dump
        .contains("DOVI configuration record"));
    // Profil 8.1 (HDR10 tabanı): taban katman eşlenir, Dolby Vision kaydı çıktıya geçmez.
    for to in [Webm, Gif] {
        let out = run(&p81, to).unwrap_or_else(|e| panic!("{to:?}: {e:?}"));
        assert_sdr(&info(&out.files[0]), &format!("8.1 → {to:?}"));
    }
}

#[test]
fn pq_peak_is_measured_so_sdr_range_content_is_not_darkened() {
    // Desenin tepesi 203 nit (SDR beyazı). Ölçekleyici tepeyi bilmeseydi PQ'nun 10 000 nitine
    // göre eşler, beyaz ~147/255'e, gri ~90'a inerdi. Ölçülen tepeyle SDR aslına döner.
    let d = tempfile::tempdir().unwrap();
    let pq = hdr_patches(d.path(), "pq.mkv", "smpte2084", "ffv1", 2);
    for to in [Webm, Gif] {
        let out = run(&pq, to).unwrap();
        let c = patch_colors(&out.files[0]);
        assert_tone_mapped(&c, &format!("{to:?}"));
        assert!(c[0][1] >= 225, "{to:?}: beyaz {c:?}");
        // %50 gri (128) civarında.
        assert!((110..=145).contains(&c[1][1]), "{to:?}: gri {c:?}");
    }
    // HLG'de tepe ölçülmez (BT.2100'ün 1000 nitlik başvurusu): beyaz daha koyu kalır.
    let hlg = hdr_patches(d.path(), "hlg.mov", "arib-std-b67", "prores_ks", 2);
    let c = patch_colors(&run(&hlg, Webm).unwrap().files[0]);
    assert!((140..=190).contains(&c[0][1]), "HLG beyaz {c:?}");
}

// Aynı test sürecindeki işler tek GPU yuvası için yarışmasın.
// Alt testler kendi süreçlerinde ayrı bir mutex kullanır.
static GPU_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[test]
fn gpu_falls_back_and_leaves_no_partial_files() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    use pf_convert::{convert_with_gpu, Gpu, GpuApi, HwVideo};
    let absent = Gpu {
        api: GpuApi::Vaapi,
        device: Some("/dev/dri/renderD99999".into()),
        name: "yok".into(),
    };
    // 96×96 GPU eşiğinin altında (doğrudan CPU); 320×240'ta GPU denenir ve başarısız olur.
    for size in ["96x96", "320x240"] {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("in.avi");
        lavfi(
            &src,
            0.4,
            &format!("testsrc2=s={size}"),
            None,
            &["-c:v", "mpeg4"],
        );
        let cancel = AtomicBool::new(false);
        // Bileşensiz: GPU başarısız olunca CPU'ya dönülemez, `needsH264` (döngü yok), dosya yok.
        let gpu_calls = std::sync::atomic::AtomicUsize::new(0);
        let gpu_started = || {
            gpu_calls.fetch_add(1, Ordering::SeqCst);
        };
        let ctl = Control {
            cancel: &cancel,
            progress: &|_| {},
            gpu_started: &gpu_started,
            gpu_waiting: &|| {},
            dir_created: &|_| {},
        };
        let r = convert_with_gpu(
            &src,
            Mp4,
            &Options::default(),
            &ctl,
            HwVideo::On,
            Some(&absent),
        );
        if cfg!(windows) {
            // Bileşen gerekmez: kart çalışmayınca iş CPU'da biter.
            fs::remove_file(&r.unwrap().files[0]).unwrap();
        } else {
            assert_eq!(r, Err(ConvertError::NeedsH264), "{size}");
        }
        assert_eq!(files_in(dir.path()), ["in.avi"], "{size}");
        assert!(gpu_calls.load(Ordering::SeqCst) <= 1, "{size}");
        if !h264() {
            atlandi!(kismi, "GPU → CPU geri dönüşü {size}");
            continue;
        }
        let out = convert_with_gpu(
            &src,
            Mp4,
            &with_h264(),
            &Control::new(&cancel, &|_| {}),
            HwVideo::On,
            Some(&absent),
        )
        .unwrap();
        assert!(out.files[0].is_file());
        assert_eq!(info(&out.files[0]).video.as_deref(), Some("h264"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}

#[test]
fn gpu_real_encoder() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    use pf_convert::{convert_with_gpu, probe_gpu, HwVideo};
    if std::env::var("PF_TEST_GPU").as_deref() != Ok("1") {
        atlandi!(@ "PF_TEST_GPU", "tam", "gerçek GPU kodlaması");
        return;
    }
    let gpu = probe_gpu(&ffmpeg())
        .expect("GPU yuvası alınamadı")
        .expect("GPU bulunamadı");
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("in.avi");
    lavfi(&plain, 1.0, "testsrc2=s=640x360", None, &["-c:v", "mpeg4"]);
    // Saniyede 59,94 kareli 720p yayın: AMD sürücüsü ilk karede sonsuz döngüye giriyordu.
    let broadcast = dir.path().join("yayin.ts");
    let bt709 = "testsrc2=s=1280x720:r=60000/1001,setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:chroma_location=left";
    lavfi(
        &broadcast,
        0.5,
        bt709,
        None,
        &["-c:v", "mpeg2video", "-q:v", "4"],
    );
    let cancel = AtomicBool::new(false);
    for src in [plain, broadcast] {
        let out = convert_with_gpu(
            &src,
            Mp4,
            &Options::default(),
            &Control::new(&cancel, &|_| {}),
            HwVideo::On,
            Some(&gpu),
        )
        .unwrap();
        assert_hw_encoder(&out.files[0], gpu.api);
        // Kodlayıcı kartın, sürücünün ve çekirdeğin adını görüntünün içine yazıyordu.
        let b = std::fs::read(&out.files[0]).unwrap();
        for name in ["VAAPI ", "Vulkan video ", "Mesa ", "radv"] {
            let found = b.windows(name.len()).any(|w| w == name.as_bytes());
            assert!(!found, "{name}");
        }
    }
}

fn assert_hw_encoder(file: &std::path::Path, api: pf_convert::GpuApi) {
    let info = Command::new(ffmpeg()).arg("-i").arg(file).output().unwrap();
    let log = String::from_utf8_lossy(&info.stderr);
    // Derleme başlığında kullanılmayan kodlayıcılar da listelenir.
    let expected = match api {
        pf_convert::GpuApi::Nvenc => "h264_nvenc",
        pf_convert::GpuApi::Vaapi => "h264_vaapi",
        pf_convert::GpuApi::Vulkan => "h264_vulkan",
    };
    assert!(
        log.contains("Video: h264")
            && log
                .lines()
                .any(|l| l.trim_start().starts_with("encoder") && l.ends_with(expected)),
        "{log}"
    );
}

/// Ayrı süreç: diğer sınamaların PF_FFMPEG'ine ve GPU yuvasına dokunma.
#[cfg(all(target_os = "linux", debug_assertions))]
#[test]
fn gpu_midstream_failure_restarts_and_cancel_stops() {
    use pf_convert::{convert_with_gpu, Gpu, GpuApi, HwVideo};
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("PF_MOCK_GPU").is_none() {
        let runtime = tempfile::tempdir().unwrap();
        let script = runtime.path().join("ffmpeg");
        fs::write(&script,r#"#!/bin/sh
for arg do last=$arg; done
case " $* " in
  *" h264_nvenc "*)
    [ -z "${PF_OPENH264_FD+x}" ] || exit 7
    echo yarım > "${last#file:}"
    printf 'frame=12\nout_time_us=500000\nprogress=continue\n'
    exit 1 ;;
  *" libopenh264 "*)
    # Bileşen yalnızca bu çağrıya devredilir: ortamda ve açık dosya tanıtıcısı olarak.
    case "$(readlink "/proc/$$/fd/${PF_OPENH264_FD:-yok}")" in
      /memfd:*) ;;
      *) echo "Unable to create encoder" >&2; exit 1 ;;
    esac
    echo tam > "${last#file:}"
    printf 'frame=25\nout_time_us=1000000\nprogress=end\n' ;;
  *)
    printf "Input #0, avi, from 'a':\n  Duration: 00:00:01.00, start: 0\n  Stream #0:0: Video: mpeg4, yuv420p, 320x240, 25 fps\n" >&2
    exit 1 ;;
esac
"#).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "gpu_midstream_failure_restarts_and_cancel_stops",
                "--nocapture",
            ])
            .env("PF_MOCK_GPU", "1")
            .env("PF_FFMPEG", &script)
            .env("XDG_RUNTIME_DIR", runtime.path())
            .status()
            .unwrap();
        assert!(result.success());
        return;
    }
    let card = Gpu {
        api: GpuApi::Nvenc,
        name: "NVIDIA".into(),
        device: None,
    };
    // Bileşensiz: GPU yarıda kalınca `needsH264`; CPU denemesi açılmaz, yarım dosya silinir.
    {
        let d = tempfile::tempdir().unwrap();
        let src = fixture(d.path(), "clip.avi");
        let cancel = AtomicBool::new(false);
        let result = convert_with_gpu(
            &src,
            Mp4,
            &Options::default(),
            &Control::new(&cancel, &|_| {}),
            HwVideo::On,
            Some(&card),
        );
        assert_eq!(result, Err(ConvertError::NeedsH264));
        assert_eq!(files_in(d.path()), ["clip.avi"]);
    }
    if !h264() {
        atlandi!(kismi, "GPU yarıda kalınca CPU'da yeniden başlama");
        return;
    }
    for stop in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let src = fixture(d.path(), "clip.avi");
        let cancel = AtomicBool::new(false);
        let points = Mutex::new(Vec::new());
        let progress = |value| {
            points.lock().unwrap().push(value);
            if stop && value > 0.1 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let result = convert_with_gpu(
            &src,
            Mp4,
            &with_h264(),
            &Control::new(&cancel, &progress),
            HwVideo::On,
            Some(&card),
        );
        if stop {
            assert_eq!(result, Err(ConvertError::Cancelled));
            assert_eq!(files_in(d.path()), ["clip.avi"]);
        } else {
            assert_eq!(
                fs::read_to_string(&result.unwrap().files[0]).unwrap(),
                "tam\n"
            );
            assert!(points
                .into_inner()
                .unwrap()
                .windows(2)
                .any(|w| w[1] == 0.0 && w[0] > 0.1));
            assert_eq!(files_in(d.path()), ["clip.avi", "clip.mp4"]);
        }
    }
}

/// Ekran kartı sürücüsü ilk karede takılabiliyor: iş onu bekleyip hatayla bitmez, işlemciyle denenir.
#[cfg(all(target_os = "linux", debug_assertions))]
#[test]
fn a_card_that_never_answers_is_given_up() {
    use pf_convert::{convert_with_gpu, Gpu, GpuApi, HwVideo};
    use std::os::unix::fs::PermissionsExt;
    if std::env::var_os("PF_MOCK_GPU").is_none() {
        let runtime = tempfile::tempdir().unwrap();
        let script = runtime.path().join("ffmpeg");
        let sh = r#"#!/bin/sh
for arg do last=$arg; done
case " $* " in
  *" h264_vaapi "*)
    ulimit -S -d > "$0.kart"
    echo yarım > "${last#file:}"
    printf 'frame=0\ntotal_size=48\nout_time_us=N/A\nprogress=continue\n'
    exec sleep 30 ;;
  *" libopenh264 "*)
    echo tam > "${last#file:}"
    printf 'frame=25\nout_time_us=1000000\nprogress=end\n' ;;
  *)
    ulimit -S -d > "$0.bak"
    printf "Input #0, avi, from 'a':\n  Duration: 00:00:01.00, start: 0\n  Stream #0:0: Video: mpeg4, yuv420p, 320x240, 25 fps\n" >&2
    exit 1 ;;
esac
"#;
        fs::write(&script, sh).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        // İşçi gibi: bellek sınırı olan bir süreçten başlar.
        let ok = Command::new("sh")
            .args(["-c", r#"ulimit -S -d 4194304 && exec "$0" "$@""#])
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "a_card_that_never_answers_is_given_up",
                "--nocapture",
            ])
            .env("PF_MOCK_GPU", "1")
            .env("PF_GPU_FIRST_MS", "300")
            .env("PF_FFMPEG", &script)
            .env("XDG_RUNTIME_DIR", runtime.path())
            .status()
            .unwrap();
        assert!(ok.success());
        // Kart sürücüsü çok yer ayırıp az kullanır, sınır yalnız ona geçmez.
        let limit = |call: &str| fs::read_to_string(runtime.path().join(call)).unwrap();
        assert_eq!(limit("ffmpeg.bak").trim(), "4194304");
        assert_ne!(limit("ffmpeg.kart").trim(), "4194304");
        return;
    }
    let card = Gpu {
        api: GpuApi::Vaapi,
        name: "AMD".into(),
        device: Some("/dev/dri/renderD128".into()),
    };
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.avi");
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    let start = Instant::now();
    let out = convert_with_gpu(&src, Mp4, &with_h264(), &ctl, HwVideo::On, Some(&card));
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    if h264() {
        let text = fs::read_to_string(&out.unwrap().files[0]).unwrap();
        assert_eq!(text, "tam\n");
    } else {
        assert_eq!(out, Err(ConvertError::NeedsH264));
        assert_eq!(files_in(d.path()), ["clip.avi"]);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn gpu_readonly_out_dir_does_not_start_gpu_or_retry() {
    use pf_convert::{convert_with_gpu, Gpu, GpuApi, HwVideo};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicUsize;

    let src_dir = tempfile::tempdir().unwrap();
    // GPU eşiğine (her kenar ≥ 128) giren en küçük yeniden kodlamalık MPEG-4 kaynak.
    let src = src_dir.path().join("ok_size.avi");
    let st = Command::new(ffmpeg())
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x128:r=25:d=0.2",
            "-c:v",
            "mpeg4",
            "-q:v",
            "8",
        ])
        .arg(&src)
        .status()
        .unwrap();
    assert!(st.success());

    let out_dir = tempfile::tempdir().unwrap();
    fs::set_permissions(out_dir.path(), fs::Permissions::from_mode(0o555)).unwrap();

    let cancel = AtomicBool::new(false);
    let points = Mutex::new(Vec::new());
    let gpu_calls = AtomicUsize::new(0);
    let progress = |v| points.lock().unwrap().push(v);
    let gpu_started = || {
        gpu_calls.fetch_add(1, Ordering::SeqCst);
    };
    let ctl = Control {
        cancel: &cancel,
        progress: &progress,
        gpu_started: &gpu_started,
        gpu_waiting: &|| {},
        dir_created: &|_| {},
    };
    let card = Gpu {
        api: GpuApi::Nvenc,
        name: "NVIDIA".into(),
        device: None,
    };
    let opts = Options {
        out_dir: Some(out_dir.path().to_path_buf()),
        ..Options::default()
    };

    let result = convert_with_gpu(&src, Mp4, &opts, &ctl, HwVideo::On, Some(&card));
    // Geçici dizin silinebilsin diye izni hemen geri aç.
    let _ = fs::set_permissions(out_dir.path(), fs::Permissions::from_mode(0o755));

    assert_eq!(result, Err(ConvertError::ReadOnly));
    assert_eq!(
        gpu_calls.load(Ordering::SeqCst),
        0,
        "yazma izni olmayan çıktı klasöründe gpu_started tetiklenmemeli"
    );
    assert!(
        !points.into_inner().unwrap().contains(&0.0),
        "yazma izni hatasında ilerleme sıfırlanıp CPU'da yeniden denenmemeli"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn gpu_4k_tenbit_stays_within_memory_margin() {
    let _guard = GPU_TEST.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("PF_TEST_GPU").as_deref() != Ok("1") {
        atlandi!(@ "PF_TEST_GPU", "tam", "4K 10 bit GPU bellek payı");
        return;
    }
    use pf_convert::{convert_with_gpu, probe_gpu, HwVideo};

    if let Some(src_path) = std::env::var_os("PF_TEST_4K_MEM_SRC") {
        let src = PathBuf::from(src_path);
        let out_dir = PathBuf::from(std::env::var_os("PF_TEST_4K_MEM_OUT").unwrap());
        let gpu = probe_gpu(&ffmpeg())
            .expect("GPU yuvası alınamadı")
            .expect("PF_TEST_GPU=1 iken GPU bulunamadı");
        let out = convert_with_gpu(
            &src,
            Mp4,
            &Options {
                out_dir: Some(out_dir),
                ..Options::default()
            },
            &Control::new(&AtomicBool::new(false), &|_| {}),
            HwVideo::On,
            Some(&gpu),
        )
        .unwrap();
        assert_eq!(out.files.len(), 1);
        // Başarılı CPU geri dönüşü, donanım sınamasını geçirmemeli.
        // Yalnızca bu alt testin başlattığı süreçler. Üreteç ve diğer testler hariç.
        // Linux'ta `getrusage(RUSAGE_CHILDREN)` ru_maxrss değeri KiB cinsindendir.
        // Tavan: 1,5 GiB = 1536 MiB = 1_572_864 KiB; %95 sınırı = 1_494_220 KiB (~1459,2 MiB).
        let mut ru = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        let rc = unsafe { libc::getrusage(libc::RUSAGE_CHILDREN, ru.as_mut_ptr()) };
        assert_eq!(rc, 0);
        let peak_kib = unsafe { ru.assume_init() }.ru_maxrss as u64;
        let limit_kib = 1536 * 1024 * 95 / 100;
        eprintln!("4K GPU yolu, alt süreç tepe RSS: {peak_kib} KiB (VRAM değil)");
        assert!(
            peak_kib <= limit_kib,
            "4K 10 bit GPU yolunda RSS 1,5 GiB tavanının %95'ini aştı: {peak_kib} KiB ({:.1} MiB) > {limit_kib} KiB",
            peak_kib as f64 / 1024.0
        );
        assert_hw_encoder(&out.files[0], gpu.api);
        return;
    }

    // 4K30 10 bit (2 sn, 60 kare) sentetik MKV üret; alt süreçte dönüştürüp tepe RSS'yi ölç.
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("4k10b.mkv");
    let out_dir = d.path().join("out");
    fs::create_dir(&out_dir).unwrap();
    let gen = Command::new(ffmpeg())
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=3840x2160:r=30:d=2",
            "-vf",
            "format=yuv420p10le",
            "-c:v",
            "ffv1",
            "-level",
            "3",
        ])
        .arg(&src)
        .status()
        .unwrap();
    assert!(gen.success());

    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "gpu_4k_tenbit_stays_within_memory_margin",
            "--nocapture",
        ])
        .env("PF_TEST_GPU", "1")
        .env("PF_TEST_4K_MEM_SRC", &src)
        .env("PF_TEST_4K_MEM_OUT", &out_dir)
        .status()
        .unwrap();
    assert!(child.success());
}

#[test]
fn previews_are_small_and_skip_audio() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let image = pf_convert::thumbnail(&root.join("clip.mp4")).unwrap();
    assert_eq!(image::load_from_memory(&image).unwrap().width(), 96);
    assert!(pf_convert::thumbnail(&root.join("tone.mp3")).is_none());
    assert!(pf_convert::thumbnail(&root.join("audio_only.webm")).is_none());
}
