//! Videodan ve sesten çıktıya girmeyenler: altyazı, öteki ses parçaları, kapak resmi, kaydın devamı.
//! Kaynaklar paketlenen ffmpeg'le (`PF_FFMPEG`) kurulur.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use pf_convert::{convert, Control, Options, Output};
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
    let one = fixture(d.path(), "tone.ogg");
    let bytes = fs::read(&one).unwrap();
    assert!(run(&one, Wav, false).notes.is_empty());
    // İkinci kaydın akış numarası başkadır.
    ffmpeg(
        d.path(),
        &[
            "-i",
            "tone.ogg",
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
