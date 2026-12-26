//! Videodan ve sesten çıktıya girmeyenler: altyazı, öteki ses parçaları, kapak resmi, kaydın devamı.
//! Kaynaklar paketlenen ffmpeg'le (`PF_FFMPEG`) kurulur.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::Format::{self, *};

/// ffmpeg'i çalıştırır; standart çıktısını döner.
fn ffmpeg(dir: &Path, args: &[&str]) -> String {
    let bin = std::env::var_os("PF_FFMPEG").expect("PF_FFMPEG ayarlı değil");
    let o = Command::new(bin)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{args:?}: {err}");
    String::from_utf8(o.stdout).unwrap()
}

/// `ffmpeg -i` dökümünde verilen türdeki akış satırları.
fn streams(path: &Path, kind: &str) -> Vec<String> {
    let bin = std::env::var_os("PF_FFMPEG").unwrap();
    let o = Command::new(bin).arg("-i").arg(path).output().unwrap();
    String::from_utf8_lossy(&o.stderr)
        .lines()
        .filter(|l| l.contains("Stream #0:") && l.contains(kind))
        .map(str::to_owned)
        .collect()
}

fn fixture(dir: &Path, name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    fs::copy(from.join(name), dir.join(name)).unwrap();
    dir.join(name)
}

fn run(src: &Path, to: Format, keep_metadata: bool) -> Output {
    let cancel = AtomicBool::new(false);
    let opts = Options {
        keep_metadata,
        ..Options::default()
    };
    let ctl = Control::new(&cancel, &|_| {});
    convert(src, to, &opts, &ctl).unwrap_or_else(|e| panic!("{src:?} → {to:?}: {e}"))
}

const SRT: &str = "1\n00:00:00,200 --> 00:00:00,900\nMerhaba dünya, ğüşiöç\n\n2\n00:00:01,000 --> 00:00:01,500\nİkinci satır\n\n";

#[test]
fn text_subtitles_go_along_and_the_rest_is_named() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    fs::write(d.path().join("a.srt"), SRT).unwrap();
    for codec in ["srt", "ass"] {
        let name = format!("{codec}.mkv");
        ffmpeg(
            d.path(),
            &[
                "-i",
                "clip.mp4",
                "-i",
                "a.srt",
                "-map",
                "0",
                "-map",
                "1",
                "-c",
                "copy",
                "-c:s",
                codec,
                "-metadata:s:s:0",
                "language=tur",
                &name,
            ],
        );
        let src = d.path().join(&name);
        for (to, kind) in [(Mp4, "mov_text"), (Mov, "mov_text"), (Webm, "webvtt")] {
            let out = run(&src, to, false);
            assert!(out.notes.is_empty(), "{to:?}: {:?}", out.notes);
            let found = streams(&out.files[0], "Subtitle: ");
            assert_eq!(found.len(), 1, "{to:?}");
            assert!(found[0].contains("(tur)") && found[0].contains(kind));
            let file = out.files[0].to_str().unwrap();
            let text = ffmpeg(d.path(), &["-i", file, "-map", "0:s", "-f", "srt", "-"]);
            for line in SRT.lines().filter(|l| l.contains(' ')) {
                assert!(text.contains(line), "{to:?}: {text}");
            }
            // Aynı altyazı MKV'ye geri de girer.
            let back = run(&out.files[0], Mkv, false);
            assert!(back.notes.is_empty());
            assert_eq!(streams(&back.files[0], "Subtitle: ").len(), 1);
        }
        for to in [Avi, Gif] {
            assert_eq!(run(&src, to, false).notes, ["subtitles"], "{to:?}");
        }
        // Ses dosyasında altyazı beklenmez.
        assert!(run(&src, Mp3, false).notes.is_empty());
    }
}

/// Okunamayan altyazı satırı videoyu düşürmez: video yine çevrilir, eksik olan söylenir.
#[test]
fn unreadable_subtitles_do_not_stop_the_video() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    // Türkçe Windows kodlaması (UTF-8 değil).
    let latin: Vec<u8> = SRT.chars().map(|c| c as u32 as u8).collect();
    fs::write(d.path().join("a.srt"), latin).unwrap();
    ffmpeg(
        d.path(),
        &[
            "-i", "clip.mp4", "-i", "a.srt", "-map", "0", "-map", "1", "-c", "copy", "a.mkv",
        ],
    );
    let out = run(&d.path().join("a.mkv"), Mp4, false);
    assert_eq!(out.notes, ["subtitles"]);
    assert_eq!(streams(&out.files[0], "Video: ").len(), 1);
}

/// Uydu kanalının tamamı kaydedilmiş dosyada birden çok yayın olur: biri alınır, ötekilerin kaldığı söylenir.
#[test]
fn a_recording_of_two_channels_keeps_one() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.ts");
    ffmpeg(
        d.path(),
        &[
            "-i",
            "clip.ts",
            "-i",
            "clip.ts",
            "-map",
            "0",
            "-map",
            "1",
            "-c",
            "copy",
            "-program",
            "title=Bir:st=0:st=1",
            "-program",
            "title=Iki:st=2:st=3",
            "iki.ts",
        ],
    );
    let src = d.path().join("iki.ts");
    for (to, sounds) in [(Mp4, 1), (Mkv, 1), (Webm, 1), (Mp3, 1), (M4a, 1), (Gif, 0)] {
        let out = run(&src, to, false);
        assert_eq!(out.notes, ["otherChannels"], "{to:?}");
        assert_eq!(streams(&out.files[0], "Audio: ").len(), sounds, "{to:?}");
    }
}

/// Akış kopyası ilk anahtar kareyi bekler. Hiçbir karesi öyle işaretlenmemiş dosyada görüntü hiç yazılmıyor, iş yine
/// de başarılı sayılıyordu.
#[test]
fn a_video_without_key_frames_does_not_lose_its_picture() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    let film = ["-i", "clip.mp4", "-c:v", "mpeg4", "-g", "100"];
    ffmpeg(d.path(), &[&film[..], &["-c:a", "copy", "a.mp4"]].concat());
    // Anahtar karelerin listesi (`stss`) olmayan bir kareyi gösterir.
    let src = d.path().join("a.mp4");
    let mut b = fs::read(&src).unwrap();
    let first = b.windows(4).position(|w| w == b"stss").unwrap() + 12;
    b[first..first + 4].copy_from_slice(&9999_u32.to_be_bytes());
    fs::write(&src, b).unwrap();
    let frames = |more: &[&str], file: &str| {
        let list = ["-i", file, "-map", "0:v"];
        let end = ["-f", "framecrc", "-"];
        let out = ffmpeg(d.path(), &[&list[..], more, &end].concat());
        out.lines().filter(|l| !l.starts_with('#')).count()
    };
    assert_eq!(frames(&["-c", "copy"], "a.mp4"), 0);
    let out = run(&src, Avi, false);
    assert_eq!(frames(&[], out.files[0].to_str().unwrap()), 50);
}

/// 4K kayıtta ses ancak ilk megabaytlardan sonra gelir; ffmpeg kendi sınırında (5 MB) durunca okunamamış sayılıyordu.
#[test]
fn sound_that_comes_after_many_megabytes_is_found() {
    let d = tempfile::tempdir().unwrap();
    ffmpeg(
        d.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=25:d=3,noise=alls=100:allf=t",
            "-itsoffset",
            "2.4",
            "-f",
            "lavfi",
            "-i",
            "sine=d=0.6",
            "-c:v",
            "mpeg2video",
            "-q:v",
            "1",
            "-c:a",
            "aac",
            "-f",
            "mpegts",
            "a.ts",
        ],
    );
    let src = d.path().join("a.ts");
    assert!(fs::metadata(&src).unwrap().len() > 7_000_000);
    for to in [Mkv, Mp3] {
        let out = run(&src, to, false);
        assert!(out.notes.is_empty(), "{to:?}: {:?}", out.notes);
        assert_eq!(streams(&out.files[0], "Audio: ").len(), 1, "{to:?}");
    }
}

/// Program değişince ses başka akışa geçebilir: baştaki akışla yetinilirse film sessiz sürer.
#[test]
fn sound_that_moves_to_another_track_is_not_cut_off() {
    let d = tempfile::tempdir().unwrap();
    let sine = |f: &str| format!("sine=f={f}:d=9");
    ffmpeg(
        d.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=160x120:r=25:d=18",
            "-f",
            "lavfi",
            "-i",
            &sine("300"),
            "-itsoffset",
            "9",
            "-f",
            "lavfi",
            "-i",
            &sine("500"),
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-c:v",
            "mpeg2video",
            "-c:a",
            "mp2",
            "-f",
            "mpegts",
            "a.ts",
        ],
    );
    let src = d.path().join("a.ts");
    let out = run(&src, Mkv, false);
    assert_eq!(streams(&out.files[0], "Audio: ").len(), 2);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    assert_eq!(run(&src, Mp3, false).notes, ["otherAudio"]);
}

/// `ts` akışının (188 baytlık paketler) numarası.
fn stream_of(p: &[u8]) -> u16 {
    u16::from_be_bytes([p[1] & 0x1F, p[2]])
}

/// Kötü çekişte ya da yarım indirmede tek bir ses paketi eksilebilir: görüntü yine kodlanmadan geçer.
#[test]
fn a_lost_sound_packet_does_not_touch_the_picture() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.ts");
    let film = fs::read(&src).unwrap();
    let mut packets: Vec<&[u8]> = film.chunks(188).collect();
    let sound: Vec<usize> = (0..packets.len())
        .filter(|i| stream_of(packets[*i]) == 0x101)
        .collect();
    packets.remove(sound[sound.len() / 2]);
    let hurt = d.path().join("eksik.ts");
    fs::write(&hurt, packets.concat()).unwrap();
    let picture = |file: &Path| {
        let file = file.to_str().unwrap();
        ffmpeg(
            d.path(),
            &["-i", file, "-map", "0:v", "-c", "copy", "-f", "md5", "-"],
        )
    };
    for to in [Mp4, Mkv, Mov] {
        let (whole, out) = (run(&src, to, false), run(&hurt, to, false));
        assert_eq!(picture(&whole.files[0]), picture(&out.files[0]), "{to:?}");
        assert_eq!(streams(&out.files[0], "Audio: ").len(), 1, "{to:?}");
        assert!(out.notes.is_empty(), "{to:?}: {:?}", out.notes);
    }
}

/// Kaydedici bazı karelerin zamanını yazmaz: MKV'ye kopya bu yüzden düşüyordu.
#[test]
fn a_picture_without_a_time_is_copied() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.ts");
    let mut b = fs::read(&src).unwrap();
    let mut n = 0;
    for p in b.as_chunks_mut::<188>().0 {
        let start = 4 + if p[3] & 0x20 != 0 {
            1 + usize::from(p[4])
        } else {
            0
        };
        if stream_of(p) == 0x100 && p[1] & 0x40 != 0 {
            n += 1;
            if n % 10 == 0 {
                p[start + 7] &= 0x3F;
            }
        }
    }
    fs::write(&src, b).unwrap();
    for to in [Mkv, Mp4] {
        let file = run(&src, to, false).files.remove(0);
        let list = [
            "-i",
            file.to_str().unwrap(),
            "-map",
            "0:v",
            "-c",
            "copy",
            "-f",
            "framecrc",
            "-",
        ];
        let frames = ffmpeg(d.path(), &list);
        let frames = frames.lines().filter(|l| !l.starts_with('#')).count();
        assert_eq!(frames, 50, "{to:?}");
    }
}

/// İndirilen filmin önünde başka akış numaralarıyla yazılmış bir reklam olabilir: reklamın görüntüsü alınıyor, film
/// sessizce kayboluyordu. İkincisinde reklam ffmpeg'in baktığı 30 saniyeden uzundur.
#[test]
fn the_film_behind_an_advert_is_converted() {
    let d = tempfile::tempdir().unwrap();
    let part = |name: &str, size: &str, secs: u32, first: u32, pmt: &str| {
        let video = format!("testsrc2=s={size}:r=10:d={secs}");
        let sound = format!("sine=f={}:d={secs}", 300 + first);
        let ids = [format!("0:{first}"), format!("1:{}", first + 1)];
        ffmpeg(
            d.path(),
            &[
                "-f",
                "lavfi",
                "-i",
                &video,
                "-f",
                "lavfi",
                "-i",
                &sound,
                "-c:v",
                "mpeg2video",
                "-c:a",
                "mp2",
                "-streamid",
                &ids[0],
                "-streamid",
                &ids[1],
                "-mpegts_pmt_start_pid",
                pmt,
                name,
            ],
        );
        fs::read(d.path().join(name)).unwrap()
    };
    for (advert, film, pmt) in [(4, 20, "480"), (4, 20, "4096"), (40, 120, "4096")] {
        let whole = [
            part("reklam.ts", "160x120", advert, 481, "480"),
            part("film.ts", "128x96", film, 256, pmt),
        ];
        let src = d.path().join("inen.ts");
        fs::write(&src, whole.concat()).unwrap();
        for to in [Mkv, Avi, Mp3] {
            let out = run(&src, to, false);
            let ctx = format!("{advert} sn reklam, {pmt} → {to:?}: {:?}", out.notes);
            assert_eq!(out.notes, ["otherParts"], "{ctx}");
            let sound = streams(&out.files[0], "Audio: ");
            assert_eq!(sound.len(), 1, "{ctx}");
            if to != Mp3 {
                let picture = streams(&out.files[0], "Video: ");
                assert!(
                    picture.len() == 1 && picture[0].contains("128x96"),
                    "{ctx} {picture:?}"
                );
            }
            let list = [
                "-i",
                out.files[0].to_str().unwrap(),
                "-map",
                "0:a",
                "-f",
                "framecrc",
                "-",
            ];
            let last = ffmpeg(d.path(), &list);
            let rate = last
                .lines()
                .find_map(|l| l.strip_prefix("#sample_rate 0: "))
                .unwrap();
            let end: f64 = last
                .lines()
                .last()
                .unwrap()
                .split(',')
                .nth(1)
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            let secs = end / rate.parse::<f64>().unwrap();
            assert!((secs - f64::from(film)).abs() < 1.0, "{ctx}: {secs} sn");
        }
    }
}

/// Çözülemeyen ses (bozuk kayıt, ffmpeg'in bilmediği tür) görüntüyü düşürmez, sessizce de kaybolmaz.
#[test]
fn unreadable_sound_does_not_stop_the_video() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.ts");
    ffmpeg(
        d.path(),
        &[
            "-i", "clip.ts", "-f", "lavfi", "-i", "sine=d=2", "-map", "0:v", "-map", "0:a", "-map",
            "1", "-c", "copy", "-c:a:1", "mp2", "iki.ts",
        ],
    );
    let two = d.path().join("iki.ts");
    for file in [&src, &two] {
        let mut b = fs::read(file).unwrap();
        // İlk ses akışının (0x101) içeriği bozulur; paket başları kalır.
        for p in b.as_chunks_mut::<188>().0 {
            if (p[1] & 0x1F, p[2]) == (1, 1) {
                let from = if p[1] & 0x40 != 0 { 40 } else { 8 };
                p[from..].fill(0x55);
            }
        }
        fs::write(file, b).unwrap();
    }
    for to in [Mp4, Mkv, Webm, Avi] {
        let out = run(&src, to, false);
        assert_eq!(out.notes, ["unreadableSound"], "{to:?}");
        assert_eq!(streams(&out.files[0], "Video: ").len(), 1, "{to:?}");
    }
    assert!(run(&src, Gif, false).notes.is_empty());
    // Yanında okunan bir ses varsa öteki parçalar gibi söylenir.
    for to in [Mp4, Mkv, Mp3] {
        let out = run(&two, to, false);
        assert_eq!(out.notes, ["otherAudio"], "{to:?}");
        assert_eq!(streams(&out.files[0], "Audio: ").len(), 1, "{to:?}");
    }
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    for to in [Mp3, M4a] {
        let out = convert(&src, to, &Options::default(), &ctl);
        assert_eq!(out, Err(ConvertError::UnsupportedCodec), "{to:?}");
    }
}

/// ffmpeg'in adını bilmediği ses türü: video sessiz çıkıyor, nedeni söylenmiyordu.
#[test]
fn sound_of_an_unknown_kind_is_named() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.mkv");
    let two = d.path().join("iki.mkv");
    ffmpeg(
        d.path(),
        &[
            "-i", "clip.mkv", "-f", "lavfi", "-i", "sine=d=2", "-map", "0", "-map", "1", "-c",
            "copy", "-c:a:1", "mp2", "iki.mkv",
        ],
    );
    for file in [&src, &two] {
        let mut b = fs::read(file).unwrap();
        let at = b.windows(5).position(|w| w == b"A_AAC").unwrap();
        b[at..at + 5].copy_from_slice(b"A_YOK");
        fs::write(file, b).unwrap();
    }
    for to in [Mp4, Mov, Webm, Avi] {
        let out = run(&src, to, false);
        assert_eq!(out.notes, ["unreadableSound"], "{to:?}");
        assert!(streams(&out.files[0], "Audio: ").is_empty(), "{to:?}");
        let out = run(&two, to, false);
        assert_eq!(out.notes, ["otherAudio"], "{to:?}");
        assert_eq!(streams(&out.files[0], "Audio: ").len(), 1, "{to:?}");
    }
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    for to in [Mp3, M4a] {
        let out = convert(&src, to, &Options::default(), &ctl);
        assert_eq!(out, Err(ConvertError::UnsupportedCodec), "{to:?}");
    }
}

/// Eski kameralar (AVCHD) ve araç kameraları çekim tarihini, konumu ve modeli görüntünün içine, karelerin önüne yazar;
/// görüntü kopyalanınca bunlar da geçiyordu.
#[test]
fn a_camera_record_inside_the_picture_is_left_out() {
    const RECORD: &str = "MDPM 2009-07-14 41.0082N 28.9784E HDR-XR520";
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    fixture(d.path(), "basic.heic");
    let put = format!("h264_metadata=sei_user_data=17ee8c60-f84d-11d9-8cd6-0800200c9a66+{RECORD}");
    let mut sources = Vec::new();
    for name in ["kamera.ts", "kamera.mp4", "kamera.mkv"] {
        ffmpeg(
            d.path(),
            &["-i", "clip.mp4", "-c", "copy", "-bsf:v", &put, name],
        );
        sources.push(d.path().join(name));
    }
    // HEVC'ye ekleyen süzgeç yok: tek karelik akışta kareden (`28`) önceye elle konur.
    ffmpeg(
        d.path(),
        &[
            "-i",
            "basic.heic",
            "-map",
            "0:v:0",
            "-c",
            "copy",
            "-f",
            "hevc",
            "kare",
        ],
    );
    let one = fs::read(d.path().join("kare")).unwrap();
    let picture = one.windows(4).position(|w| w == [0, 0, 1, 0x28]).unwrap();
    let mut unit = vec![0, 0, 1, 0x4E, 1, 5, 16 + RECORD.len() as u8];
    unit.extend([0x42; 16]);
    unit.extend(RECORD.as_bytes());
    unit.push(0x80);
    let frame = [&one[..picture], &unit, &one[picture..]].concat();
    fs::write(d.path().join("kareler"), frame.repeat(25)).unwrap();
    for name in ["hevc.ts", "hevc.mp4", "hevc.mkv"] {
        ffmpeg(
            d.path(),
            &["-f", "hevc", "-i", "kareler", "-c", "copy", name],
        );
        sources.push(d.path().join(name));
    }
    let holds = |file: &Path| {
        let b = fs::read(file).unwrap();
        b.windows(RECORD.len()).any(|w| w == RECORD.as_bytes())
    };
    let picture = |file: &Path| {
        let file = file.to_str().unwrap();
        ffmpeg(d.path(), &["-i", file, "-map", "0:v", "-f", "md5", "-"])
    };
    for src in &sources {
        assert!(holds(src), "{src:?}");
        for to in [Mp4, Mov, Mkv] {
            if src.extension().is_some_and(|e| e == to.ext()) {
                continue;
            }
            let out = run(src, to, false).files.remove(0);
            assert!(!holds(&out), "{src:?} → {to:?}");
            assert_eq!(picture(&out), picture(src), "{src:?} → {to:?}");
            // İstenirse kalır.
            assert!(holds(&run(src, to, true).files[0]), "{src:?} → {to:?}");
        }
    }
}

/// Kimi kayıtta ses paketleri başlangıç noktası diye işaretlenmemiştir: kopyada hepsi atlanıyor, sessiz video
/// çıkıyordu.
#[test]
fn sound_that_is_not_marked_as_a_start_goes_along() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "clip.mkv");
    let mut b = fs::read(&src).unwrap();
    let mut blocks = 0;
    for i in 3..b.len() - 3 {
        // `SimpleBlock` (A3), boyu bir ya da iki bayt, iz 2 (ses), zaman, işaretler.
        let head =
            b[i - 2] == 0xA3 && b[i - 1] > 0x80 || b[i - 3] == 0xA3 && b[i - 2] & 0xC0 == 0x40;
        if head && b[i] == 0x82 && b[i + 3] == 0x80 {
            b[i + 3] = 0;
            blocks += 1;
        }
    }
    assert!(blocks > 50, "{blocks}");
    fs::write(&src, b).unwrap();
    for to in [Mp4, Mov, M4a] {
        let out = run(&src, to, false);
        let file = out.files[0].to_str().unwrap();
        let list = [
            "-i", file, "-map", "0:a", "-c", "copy", "-f", "framecrc", "-",
        ];
        let packets = ffmpeg(d.path(), &list);
        let packets = packets.lines().filter(|l| !l.starts_with('#')).count();
        assert!(packets >= blocks, "{to:?}: {packets}/{blocks}");
    }
}

#[test]
fn only_one_sound_track_fits_an_audio_file() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    ffmpeg(
        d.path(),
        &[
            "-i", "clip.mp4", "-map", "0:v", "-map", "0:a", "-map", "0:a", "-c", "copy", "iki.mkv",
        ],
    );
    let src = d.path().join("iki.mkv");
    for to in [Mp3, Wav, M4a] {
        assert_eq!(run(&src, to, false).notes, ["otherAudio"], "{to:?}");
    }
    // Video kabı ikisini de taşır.
    let out = run(&src, Mp4, false);
    assert!(out.notes.is_empty());
    assert_eq!(streams(&out.files[0], "Audio: ").len(), 2);
    // Ses dosyasının kendisinde iki parça.
    ffmpeg(
        d.path(),
        &[
            "-i", "clip.mp4", "-map", "0:a", "-map", "0:a", "-c", "copy", "iki.m4a",
        ],
    );
    let out = run(&d.path().join("iki.m4a"), Mp3, false);
    assert_eq!(out.notes, ["otherAudio"]);
}

#[test]
fn a_dropped_cover_picture_is_named() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    ffmpeg(
        d.path(),
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=32x32:d=1",
            "-frames:v",
            "1",
            "k.png",
        ],
    );
    let cover = |name: &str, maps: &[&str]| {
        let mut a = vec!["-i", "clip.mp4", "-i", "k.png"];
        a.extend(maps);
        a.push(name);
        ffmpeg(d.path(), &a);
        d.path().join(name)
    };
    let pic = [
        "-map",
        "1",
        "-c:v:0",
        "png",
        "-disposition:v:0",
        "attached_pic",
    ];
    let song = cover("a.flac", &[&["-map", "0:a"], &pic[..]].concat());
    for (to, keep, notes) in [
        (Mp3, false, &["coverArt"][..]),
        (Mp3, true, &[]),
        (Ogg, true, &[]),
        (Wav, true, &["coverArt"]),
        (M4a, true, &["coverArt"]),
    ] {
        assert_eq!(run(&song, to, keep).notes, notes, "{to:?} {keep}");
    }
    let film = cover(
        "a.mp4",
        &[
            "-map",
            "0",
            "-map",
            "1",
            "-c",
            "copy",
            "-c:v:1",
            "png",
            "-disposition:v:1",
            "attached_pic",
        ],
    );
    assert_eq!(run(&film, Mkv, false).notes, ["coverArt"]);
    assert_eq!(run(&film, Mp3, false).notes, ["coverArt"]);
    // Kapaksız kaynakta not yok.
    let clip = d.path().join("clip.mp4");
    for to in [Mkv, Mp3, Gif] {
        assert!(run(&clip, to, false).notes.is_empty(), "{to:?}");
    }
}

/// Film sesi çoğu zaman 5.1'dir; MP4'e, WEBM'e ve şarkı biçimlerine iki kanal yazılır.
#[test]
fn surround_sound_that_loses_channels_is_named() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    let film = |name: &str, video: &[&str], codec: &str, channels: &str| {
        let sound = ["-map", "0:a", "-c:a", codec, "-ac", channels, name];
        ffmpeg(d.path(), &[&["-i", "clip.mp4"], video, &sound].concat());
        d.path().join(name)
    };
    let picture = ["-map", "0:v", "-c:v", "copy"];
    let ac3 = film("ac3.mkv", &picture, "ac3", "6");
    let aac = film("aac.mp4", &picture, "aac", "6");
    let song = film("sarki.flac", &[], "flac", "6");
    let eight = film("sekiz.mkv", &picture, "flac", "8");
    for (src, to, channels, notes) in [
        (&ac3, Mp4, "stereo", &["surround"][..]),
        (&ac3, Mov, "stereo", &["surround"]),
        (&ac3, Webm, "stereo", &["surround"]),
        (&ac3, M4a, "stereo", &["surround"]),
        (&ac3, Mp3, "stereo", &["surround"]),
        // Kodlanmadan geçen ya da çok kanal taşıyan biçimde kayıp yok.
        (&ac3, Avi, "5.1", &[]),
        (&ac3, Flac, "5.1", &[]),
        (&ac3, Ogg, "5.1", &[]),
        (&aac, Mkv, "5.1", &[]),
        (&aac, M4a, "5.1", &[]),
        (&song, Mp3, "stereo", &["surround"]),
        (&song, M4a, "stereo", &["surround"]),
        (&song, Wav, "5.1", &[]),
        (&eight, Avi, "5.1", &["surround"]),
    ] {
        let out = run(src, to, false);
        assert_eq!(out.notes, notes, "{src:?} → {to:?}");
        let sound = streams(&out.files[0], "Audio: ");
        assert!(sound[0].contains(channels), "{src:?} → {to:?}: {sound:?}");
    }
    // İki kanallı kaynakta söylenecek bir şey yok.
    for to in [Webm, M4a, Mp3] {
        assert!(run(&d.path().join("clip.mp4"), to, false).notes.is_empty());
    }
}

/// Sessiz video, dönüştürmeden önce kabın başlığından anlaşılır.
#[test]
fn a_silent_video_is_recognised_before_converting() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    for (to, video, audio) in [
        (Mp4, "copy", "copy"),
        (Mov, "copy", "copy"),
        (Mkv, "copy", "copy"),
        (Webm, "libvpx-vp9", "libopus"),
        (Avi, "mpeg4", "ac3"),
    ] {
        let film = ["-i", "clip.mp4", "-map", "0:v", "-c:v", video];
        for (name, sound) in [
            ("sessiz", &[][..]),
            ("sesli", &["-map", "0:a", "-c:a", audio]),
        ] {
            let file = format!("{name}.{}", to.ext());
            ffmpeg(d.path(), &[&film[..], sound, &[&file]].concat());
            let path = d.path().join(&file);
            assert_eq!(
                pf_core::has_sound(&path, to),
                Some(name == "sesli"),
                "{file}"
            );
        }
        // Bizim yazdığımız dosyada da.
        let out = run(&d.path().join("sessiz.mp4"), Mkv, false);
        assert_eq!(pf_core::has_sound(&out.files[0], Mkv), Some(false));
    }
}

/// Ad, sanatçı ve albüm varsayılanda yazılmaz; şarkısını çeviren bunu sonuçta görür.
#[test]
fn song_details_that_are_not_written_are_named() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "clip.mp4");
    // Etiketleri akışında tutan OGG.
    let ogg = fixture(d.path(), "tone.ogg");
    let tagged = |name: &str, codec: &str| {
        let song = ["-i", "clip.mp4", "-map", "0:a", "-c:a", codec];
        let tags = ["-metadata", "title=Şarkı", "-metadata", "artist=Biri"];
        ffmpeg(d.path(), &[&song[..], &tags, &[name]].concat());
        d.path().join(name)
    };
    let flac = tagged("a.flac", "flac");
    let m4a = tagged("b.m4a", "aac");
    for src in [&flac, &m4a, &ogg] {
        for to in [Mp3, Wav, Flac, Ogg, M4a] {
            if src.extension().is_some_and(|e| e == to.ext()) {
                continue;
            }
            assert_eq!(run(src, to, false).notes, ["songInfo"], "{src:?} → {to:?}");
            // İstenirse yazılır; WAV'da yerleri yoktur.
            let out = run(src, to, true);
            let kept: &[&str] = if to == Wav { &["songInfo"] } else { &[] };
            assert_eq!(out.notes, kept, "{src:?} → {to:?}");
            let file = out.files[0].to_str().unwrap();
            let bin = std::env::var_os("PF_FFMPEG").unwrap();
            let o = Command::new(bin).args(["-i", file]).output().unwrap();
            let dump = String::from_utf8_lossy(&o.stderr).to_lowercase();
            assert_eq!(dump.contains("artist"), to != Wav, "{src:?} → {to:?}");
        }
    }
    // Etiketi olmayan kaynakta ve videoda not yok.
    for to in [Mp3, M4a, Mkv] {
        assert!(run(&d.path().join("clip.mp4"), to, false).notes.is_empty());
    }
}

#[test]
fn what_a_gif_leaves_out_after_thirty_seconds_is_named() {
    let d = tempfile::tempdir().unwrap();
    for (secs, notes) in [("30", &[][..]), ("32", &["afterThirtySeconds"])] {
        let video = format!("color=blue:s=32x32:r=2:d={secs}");
        let name = format!("{secs}.avi");
        ffmpeg(
            d.path(),
            &["-f", "lavfi", "-i", &video, "-c:v", "mpeg4", &name],
        );
        assert_eq!(run(&d.path().join(name), Gif, false).notes, notes, "{secs}");
    }
}

/// Art arda eklenmiş OGG kayıtları (internet radyosu): yalnız ilki çevrilir, kalanı söylenir.
#[test]
fn only_the_first_of_chained_recordings_is_used() {
    let d = tempfile::tempdir().unwrap();
    fixture(d.path(), "tone.ogg");
    // Şarkı bilgisi olmasın: bu test yalnız kaydın devamına bakar.
    let plain = ["-map_metadata", "-1", "-map_metadata:s:0", "-1"];
    ffmpeg(
        d.path(),
        &[&["-i", "tone.ogg", "-c", "copy"], &plain[..], &["bir.ogg"]].concat(),
    );
    let one = d.path().join("bir.ogg");
    let bytes = fs::read(&one).unwrap();
    assert!(run(&one, Wav, false).notes.is_empty());
    // İkinci kaydın akış numarası başkadır.
    ffmpeg(
        d.path(),
        &[
            "-i",
            "bir.ogg",
            "-c",
            "copy",
            "-serial_offset",
            "77",
            "b.ogg",
        ],
    );
    let two = [bytes, fs::read(d.path().join("b.ogg")).unwrap()].concat();
    let src = d.path().join("zincir.ogg");
    fs::write(&src, two).unwrap();
    assert_eq!(run(&src, Wav, false).notes, ["laterParts"]);
}
