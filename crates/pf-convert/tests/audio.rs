//! Ses dönüştürme. Kayıpsız yollar örnek örnek karşılaştırılır; giriş WAV'ları burada
//! üretilir. Kayıplı kaynaklar (`tone.*`) `fixtures/README.md`'de: 1 sn, sol 440 Hz, sağ
//! 660 Hz, etiketli.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use pf_convert::{convert, Control, ConvertError, Options, Output};
use pf_core::Format;

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    )
}

fn run_keep(src: &Path, to: Format, keep_metadata: bool) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    convert(
        src,
        to,
        &Options {
            keep_metadata,
            ..Options::default()
        },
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

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[derive(Debug, PartialEq)]
struct Wav {
    channels: u16,
    rate: u32,
    bits: u16,
    float: bool,
    mask: u32,
    /// Serpiştirilmiş, işaretli tam sayı (8 bit de -128..127'ye çevrilir).
    samples: Vec<i32>,
}

impl Wav {
    fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    fn channel(&self, c: usize) -> impl Iterator<Item = i32> + '_ {
        self.samples
            .iter()
            .skip(c)
            .step_by(usize::from(self.channels))
            .copied()
    }

    /// Kanalın tam ölçeğe göre RMS düzeyi.
    fn rms(&self, c: usize) -> f64 {
        let full = f64::from(1u32 << (self.bits - 1));
        let sum: f64 = self.channel(c).map(|s| (f64::from(s) / full).powi(2)).sum();
        (sum / self.frames() as f64).sqrt()
    }
}

/// WAVE_FORMAT_EXTENSIBLE yazar (her derinlik ve kanal düzeni için tek biçim).
fn write_wav(path: &Path, w: &Wav) {
    let bytes = usize::from(w.bits / 8);
    let mut data = Vec::new();
    for &s in &w.samples {
        if w.bits == 8 {
            data.push((s + 128) as u8);
        } else {
            data.extend_from_slice(&s.to_le_bytes()[..bytes]);
        }
    }
    let block = w.channels * w.bits / 8;
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&0xFFFEu16.to_le_bytes());
    fmt.extend_from_slice(&w.channels.to_le_bytes());
    fmt.extend_from_slice(&w.rate.to_le_bytes());
    fmt.extend_from_slice(&(w.rate * u32::from(block)).to_le_bytes());
    fmt.extend_from_slice(&block.to_le_bytes());
    fmt.extend_from_slice(&w.bits.to_le_bytes());
    fmt.extend_from_slice(&22u16.to_le_bytes());
    fmt.extend_from_slice(&w.bits.to_le_bytes());
    fmt.extend_from_slice(&w.mask.to_le_bytes());
    fmt.extend_from_slice(&(if w.float { 3u16 } else { 1u16 }).to_le_bytes());
    fmt.extend_from_slice(&[0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((4 + 8 + fmt.len() + 8 + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(&fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    fs::write(path, out).unwrap();
}

fn read_wav(path: &Path) -> Wav {
    let b = fs::read(path).unwrap();
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(&b[8..12], b"WAVE");
    assert_eq!(
        u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize,
        b.len() - 8,
        "RIFF boyu"
    );
    let mut pos = 12;
    let mut w = Wav {
        channels: 0,
        rate: 0,
        bits: 0,
        float: false,
        mask: 0,
        samples: Vec::new(),
    };
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &b[pos + 8..pos + 8 + len];
        let u16_at = |i: usize| u16::from_le_bytes(body[i..i + 2].try_into().unwrap());
        match id {
            b"fmt " => {
                let tag = u16_at(0);
                w.channels = u16_at(2);
                w.rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                w.bits = u16_at(14);
                w.float = tag == 3;
                if tag == 0xFFFE {
                    w.mask = u32::from_le_bytes(body[20..24].try_into().unwrap());
                    w.float = u16_at(24) == 3;
                }
            }
            b"data" => {
                let n = usize::from(w.bits / 8);
                w.samples = body
                    .chunks_exact(n)
                    .map(|c| match n {
                        1 => i32::from(c[0]) - 128,
                        2 => i32::from(i16::from_le_bytes([c[0], c[1]])),
                        3 => i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8,
                        _ => i32::from_le_bytes(c.try_into().unwrap()),
                    })
                    .collect();
            }
            _ => {}
        }
        pos += 8 + len + len % 2;
    }
    w
}

/// Tekrarlanabilir sözde rastgele sayılar (xorshift).
fn noise(seed: u32) -> impl FnMut() -> i32 {
    let mut x = seed.max(1);
    move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as i32
    }
}

/// `bits` bitlik, kanal başına farklı düzeyde (0. kanal en yüksek) gürültü + sinüs.
fn signal(channels: u16, rate: u32, bits: u16, frames: usize, mask: u32) -> Wav {
    let mut rnd = noise(7);
    let max = f64::from((1u32 << (bits - 1)) - 1);
    let mut samples = Vec::with_capacity(frames * usize::from(channels));
    for i in 0..frames {
        let t = i as f64 / f64::from(rate);
        for c in 0..channels {
            let level = 0.6 / f64::from(c + 1);
            // 3. kanal 5.1'de LFE: bas tonu.
            let freq = if c == 3 {
                60.0
            } else {
                300.0 + 100.0 * f64::from(c)
            };
            let tone = (t * 2.0 * std::f64::consts::PI * freq).sin();
            let n = f64::from(rnd()) / f64::from(i32::MAX) * 0.05;
            samples.push(((tone * level + n * level) * max).round() as i32);
        }
    }
    Wav {
        channels,
        rate,
        bits,
        float: false,
        mask,
        samples,
    }
}

const STEREO: u32 = 0x3;
/// FL FR FC LFE SL SR: ffmpeg'in "5.1(side)" düzeni.
const SIDE_5_1: u32 = 0x60F;

#[track_caller]
fn lossless_round_trip(w: &Wav) {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("kaynak.wav");
    write_wav(&src, w);
    let flac = run(&src, Format::Flac).unwrap();
    assert_eq!(flac.files, [d.path().join("kaynak.flac")]);
    assert_eq!(&fs::read(&flac.files[0]).unwrap()[..4], b"fLaC");
    fs::remove_file(&src).unwrap();
    let back = read_wav(&run(&flac.files[0], Format::Wav).unwrap().files[0]);
    assert_eq!(back.channels, w.channels);
    assert_eq!(back.rate, w.rate);
    assert_eq!(back.bits, w.bits);
    assert_eq!(back.frames(), w.frames());
    assert!(back.samples == w.samples, "örnekler değişti");
    if w.channels > 2 {
        assert_eq!(back.mask, w.mask, "kanal düzeni");
    }
}

#[test]
fn wav_flac_wav_is_bit_exact() {
    lossless_round_trip(&signal(2, 44100, 16, 30_000, STEREO));
    lossless_round_trip(&signal(2, 96000, 24, 20_000, STEREO));
    lossless_round_trip(&signal(1, 8000, 8, 5_000, 0x4));
    lossless_round_trip(&signal(6, 48000, 24, 10_000, SIDE_5_1));
}

#[test]
fn float_wav_becomes_24_bit_flac() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("f.wav");
    let mut w = signal(2, 48000, 32, 4_800, STEREO);
    w.float = true;
    // 32 bitlik float örnekler: tam sayı sinyali -1..1 aralığına çevir.
    let full = f64::from(1u32 << 31);
    w.samples = w
        .samples
        .iter()
        .map(|&s| ((f64::from(s) / full) as f32).to_bits() as i32)
        .collect();
    write_wav(&src, &w);
    let flac = run(&src, Format::Flac).unwrap();
    fs::remove_file(&src).unwrap();
    let back = read_wav(&run(&flac.files[0], Format::Wav).unwrap().files[0]);
    assert_eq!(back.bits, 24);
    assert_eq!(back.frames(), 4_800);
    let first = f64::from(f32::from_bits(w.samples[100] as u32));
    let got = f64::from(back.samples[100]) / f64::from(1 << 23);
    assert!((first - got).abs() < 1e-6, "{first} ≠ {got}");
}

/// Kayıplı biçime gidip WAV'a dönen ses: aynı uzunlukta (boşluksuz), kanallar yerinde.
#[track_caller]
fn lossy_round_trip(w: &Wav, to: Format, want_channels: u16) -> Wav {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("kaynak.wav");
    write_wav(&src, w);
    let out = run(&src, to).unwrap();
    assert_eq!(out.files, [d.path().join(format!("kaynak.{}", to.ext()))]);
    fs::remove_file(&src).unwrap();
    let back = read_wav(&run(&out.files[0], Format::Wav).unwrap().files[0]);
    assert_eq!(back.channels, want_channels);
    assert_eq!(back.bits, 16);
    assert_eq!(back.frames(), w.frames(), "uzunluk (boşluksuz kodlama)");
    back
}

#[test]
fn mp3_and_ogg_keep_length_and_levels() {
    let w = signal(2, 44100, 16, 44_100, STEREO);
    for to in [Format::Mp3, Format::Ogg] {
        let back = lossy_round_trip(&w, to, 2);
        for c in 0..2 {
            let (a, b) = (w.rms(c), back.rms(c));
            assert!((a - b).abs() / a < 0.05, "{to:?} kanal {c}: {a} → {b}");
        }
    }
}

#[test]
fn surround_to_ogg_keeps_channel_positions() {
    // Vorbis'in kanal sırası WAV'dan farklıdır; dönüşte her kanal yerinde olmalı.
    let w = signal(6, 48000, 16, 24_000, SIDE_5_1);
    let back = lossy_round_trip(&w, Format::Ogg, 6);
    for c in 0..6 {
        let (a, b) = (w.rms(c), back.rms(c));
        // LFE kanalı Vorbis'te dar bantla kodlanır; diğerleri sıkı.
        let tol = if c == 3 { 0.25 } else { 0.05 };
        assert!((a - b).abs() / a < tol, "kanal {c}: {a} → {b}");
    }
}

#[test]
fn surround_to_mp3_is_downmixed_to_stereo() {
    let w = signal(6, 48000, 16, 24_000, SIDE_5_1);
    let back = lossy_round_trip(&w, Format::Mp3, 2);
    // Kırpılma yok, ses kaybolmadı.
    assert!(back.samples.iter().all(|s| s.abs() < 32_767));
    assert!(back.rms(0) > 0.05 && back.rms(1) > 0.05);
}

#[test]
fn lossy_sources_decode_gaplessly() {
    // MP3'te LAME etiketi, M4A'da düzenleme listesi, Opus'ta pre-skip baştaki gecikmeyi ve
    // sondaki dolguyu bildirir; ffmpeg de bu dosyaları tam 1 saniyeye çözer. Opus her zaman
    // 48 kHz'e çözülür.
    for (name, rate) in [
        ("tone.mp3", 44100),
        ("tone.m4a", 44100),
        ("tone.ogg", 44100),
        ("tone_opus.ogg", 48000),
    ] {
        let d = tempfile::tempdir().unwrap();
        let out = run(&fixture(d.path(), name), Format::Wav).unwrap();
        let w = read_wav(&out.files[0]);
        assert_eq!((w.channels, w.rate, w.bits), (2, rate, 16), "{name}");
        assert_eq!(w.frames(), rate as usize, "{name}");
        // Sol 440 Hz, sağ 660 Hz, ikisi de 0.5 genlikte (RMS ≈ 0.354).
        for c in 0..2 {
            assert!(
                (w.rms(c) - 0.354).abs() < 0.03,
                "{name} kanal {c}: {}",
                w.rms(c)
            );
        }
    }
}

#[test]
fn raw_aac_is_read() {
    // ADTS'de boşluksuz çalma bilgisi yok: baştaki 1024 ısınma örneği ve son karenin
    // dolgusu sesle birlikte gelir (ffmpeg de böyle çözer: 46080 kare).
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "tone.aac");
    assert_eq!(pf_core::detect(&src).unwrap().format, Format::M4a);
    let w = read_wav(&run(&src, Format::Wav).unwrap().files[0]);
    assert_eq!((w.channels, w.rate), (2, 44100));
    assert_eq!(w.frames(), 46_080);
}

/// Metin ASCII/UTF-8 ya da UTF-16LE (ID3v2.3) olarak geçiyor mu.
fn has_text(hay: &[u8], text: &str) -> bool {
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    contains(hay, text.as_bytes()) || contains(hay, &utf16)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn tags_are_carried_when_asked() {
    let d = tempfile::tempdir().unwrap();
    let mp3 = fixture(d.path(), "tone.mp3");
    for to in [Format::Flac, Format::Ogg] {
        let out = fs::read(&run_keep(&mp3, to, true).unwrap().files[0]).unwrap();
        for tag in [
            "TITLE=Başlık",
            "ARTIST=Sanatçı",
            "ALBUM=Albüm",
            "TRACKNUMBER=3",
            "TRACKTOTAL=12",
        ] {
            assert!(contains(&out, tag.as_bytes()), "{to:?}: {tag}");
        }
    }
    let m4a = fixture(d.path(), "tone.m4a");
    let out = fs::read(&run_keep(&m4a, Format::Mp3, true).unwrap().files[0]).unwrap();
    assert_eq!(&out[..4], b"ID3\x03");
    // ID3v2.3'te Latin-1 dışı metin UTF-16 yazılır.
    let utf16: Vec<u8> = "Başlık".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(contains(&out, &utf16));
    assert!(contains(&out, b"TIT2") && contains(&out, b"TRCK"));
}

/// Ayırt edilebilir sentetik etiketler ve PNG kapakla 1 sn FLAC (`PF_FFMPEG` ile üretilir).
fn tagged_flac(dir: &Path) -> PathBuf {
    let ff = std::env::var_os("PF_FFMPEG")
        .filter(|p| !p.is_empty())
        .expect("PF_FFMPEG ayarlı değil (scripts/check.sh)");
    let cover = dir.join("kapak.png");
    let ok = std::process::Command::new(&ff)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=32x32:d=1",
            "-frames:v",
            "1",
        ])
        .arg(&cover)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let src = dir.join("etiketli.flac");
    let ok = std::process::Command::new(&ff)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=1:sample_rate=44100",
            "-i",
        ])
        .arg(&cover)
        .args([
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-ac",
            "2",
            "-c:a",
            "flac",
            "-c:v",
            "copy",
            "-disposition:v",
            "attached_pic",
            "-metadata",
            "title=GIZLI-BASLIK",
            "-metadata",
            "artist=GIZLI-SANATCI",
            "-metadata",
            "album=GIZLI-ALBUM",
            "-metadata",
            "comment=GIZLI-YORUM",
            "-metadata",
            "date=1999-09-09",
            "-metadata",
            "KISISEL_IZ=GIZLI-OZEL",
        ])
        .arg(&src)
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let b = fs::read(&src).unwrap();
    for m in ["GIZLI-BASLIK", "GIZLI-YORUM", "1999-09-09", "GIZLI-OZEL"] {
        assert!(contains(&b, m.as_bytes()), "kaynakta {m} yok");
    }
    assert!(contains(&b, b"\x89PNG"), "kaynakta kapak yok");
    src
}

/// Varsayılan (koruma kapalı): ad, sanatçı, albüm, yorum, tarih, özel etiket ve kapak çıktıya geçmez;
/// ses aynen çözülür. Koruma açıkken bilinen etiketler ve kapak geçer; özel etiketler hiçbir zaman.
#[test]
fn audio_metadata_is_removed_unless_asked() {
    let d = tempfile::tempdir().unwrap();
    let src = tagged_flac(d.path());
    let before = fs::read(&src).unwrap();
    // Tarih ID3v2.3'te yıl (TYER) olarak yazılır: yıl aranır.
    let personal = [
        "GIZLI-BASLIK",
        "GIZLI-SANATCI",
        "GIZLI-ALBUM",
        "GIZLI-YORUM",
        "1999",
    ];
    // FLAC çıktısı için kaynak: koruma açıkken üretilen (etiketli, kapaklı) MP3.
    let tagged_mp3 = run_keep(&src, Format::Mp3, true).unwrap().files.remove(0);
    for (src, to) in [
        (&src, Format::Ogg),
        (&src, Format::Mp3),
        (&src, Format::Wav),
        (&src, Format::M4a),
        (&tagged_mp3, Format::Flac),
    ] {
        let out = run_keep(src, to, false).unwrap().files.remove(0);
        let b = fs::read(&out).unwrap();
        for m in personal.iter().chain(&["GIZLI-OZEL"]) {
            assert!(!has_text(&b, m), "{to:?}: varsayılanda {m} kaldı");
        }
        assert!(
            !contains(&b, b"\x89PNG"),
            "{to:?}: varsayılanda kapak kaldı"
        );
        assert!(
            !contains(&b, b"image/png"),
            "{to:?}: varsayılanda kapak kaldı"
        );
        assert!(
            !contains(&b, b"METADATA_BLOCK_PICTURE"),
            "{to:?}: varsayılanda kapak kaldı"
        );
        // Ses okunabilir ve boyu aynı.
        let w = if to == Format::Wav {
            read_wav(&out)
        } else {
            let wav = run(&out, Format::Wav).unwrap().files.remove(0);
            let w = read_wav(&wav);
            fs::remove_file(&wav).unwrap();
            w
        };
        assert_eq!(w.channels, 2, "{to:?}");
        assert!(
            (43_000..=45_500).contains(&w.frames()),
            "{to:?}: {}",
            w.frames()
        );
        fs::remove_file(&out).unwrap();

        let out = run_keep(src, to, true).unwrap().files.remove(0);
        let b = fs::read(&out).unwrap();
        if to != Format::Wav {
            // ffmpeg `comment`'i FLAC'a DESCRIPTION olarak yazar; Pathfinder açıklama alanını hiç
            // taşımaz (koruma açıkken de). Diğer bilinen alanlar taşınır.
            for m in personal.iter().filter(|m| **m != "GIZLI-YORUM") {
                assert!(has_text(&b, m), "{to:?}: koruma açıkken {m} yok");
            }
            // OGG kapağı base64'lü METADATA_BLOCK_PICTURE yorumu olarak taşır.
            let cover: &[u8] = if to == Format::Ogg {
                b"METADATA_BLOCK_PICTURE"
            } else {
                b"\x89PNG"
            };
            // M4A'ya (ffmpeg yolu) kapak hiç taşınmaz.
            if to != Format::M4a {
                assert!(contains(&b, cover), "{to:?}: koruma açıkken kapak yok");
            }
        }
        assert!(!has_text(&b, "GIZLI-OZEL"), "{to:?}: özel etiket taşındı");
        fs::remove_file(&out).unwrap();
    }
    assert_eq!(fs::read(&src).unwrap(), before, "kaynak değişti");
}

#[test]
fn surround_opus_is_refused_clearly() {
    // Çok kanallı Opus (5.1) henüz çözülemiyor; anlaşılır bir hatayla reddedilir.
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "surround_opus.ogg");
    assert_eq!(run(&src, Format::Mp3), Err(ConvertError::UnsupportedCodec));
    assert_eq!(files_in(d.path()), ["surround_opus.ogg"]);
}

#[test]
fn damaged_files_fail_cleanly_or_keep_what_decodes() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "tone.mp3");
    let bytes = fs::read(&src).unwrap();

    // Yarıda kesilmiş MP3: elde kalan ses dönüştürülür.
    fs::write(&src, &bytes[..bytes.len() / 2]).unwrap();
    let out = run(&src, Format::Wav).unwrap();
    let w = read_wav(&out.files[0]);
    assert!(w.frames() > 10_000 && w.frames() < 44_100, "{}", w.frames());
    fs::remove_file(&out.files[0]).unwrap();

    // Başlığı bozuk WAV: dosya yazılmaz, geçici dosya kalmaz.
    let wav = d.path().join("bozuk.wav");
    write_wav(&wav, &signal(2, 44100, 16, 1000, STEREO));
    let mut b = fs::read(&wav).unwrap();
    b[22..24].copy_from_slice(&0u16.to_le_bytes()); // kanal sayısı 0
    fs::write(&wav, b).unwrap();
    assert!(run(&wav, Format::Mp3).is_err());
    assert_eq!(files_in(d.path()), ["bozuk.wav", "tone.mp3"]);
}

#[test]
fn cancel_midway_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("uzun.wav");
    write_wav(&src, &signal(2, 44100, 16, 441_000, STEREO));
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let r = convert(
        &src,
        Format::Flac,
        &Options::default(),
        &Control::new(&cancel, &progress),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert_eq!(files_in(d.path()), ["uzun.wav"]);
}

#[test]
fn progress_rises_and_ends_at_one() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.wav");
    write_wav(&src, &signal(2, 44100, 16, 200_000, STEREO));
    let seen = std::sync::Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| seen.lock().unwrap().push(p);
    convert(
        &src,
        Format::Mp3,
        &Options::default(),
        &Control::new(&cancel, &progress),
    )
    .unwrap();
    let seen = seen.into_inner().unwrap();
    assert!(seen.len() > 5, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(seen.last(), Some(&1.0));
}

#[test]
fn existing_output_is_not_overwritten() {
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "tone.ogg");
    fs::write(d.path().join("tone.mp3"), b"eski").unwrap();
    let out = run(&src, Format::Mp3).unwrap();
    assert_eq!(out.files, [d.path().join("tone (1).mp3")]);
    assert_eq!(fs::read(d.path().join("tone.mp3")).unwrap(), b"eski");
}

#[cfg(debug_assertions)]
#[test]
fn missing_lame_gives_missing_component() {
    if std::env::var_os("PF_TEST_MISSING_LAME").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "missing_lame_gives_missing_component",
                "--nocapture",
            ])
            .env("PF_TEST_MISSING_LAME", "1")
            .env("PF_LAME", "/nonexistent/libmp3lame.so.0")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let src = fixture(d.path(), "tone.ogg");
    assert_eq!(run(&src, Format::Mp3), Err(ConvertError::MissingComponent));
    assert_eq!(files_in(d.path()), ["tone.ogg"]);
}
