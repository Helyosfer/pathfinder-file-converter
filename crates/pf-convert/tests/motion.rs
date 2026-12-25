//! Hareketli resimler: yalnız ilk karesi alınan dönüşüm bunu söyler, küçültme durur.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::{AnimationDecoder, Delay, DynamicImage, Frame, ImageFormat, Rgba, RgbaImage};
use pf_convert::{
    compress, convert, CompressOutput, Control, ConvertError, Method, Options, Output,
};
use pf_core::{targets, Format};

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    convert(src, to, &Options::default(), &ctl)
}

fn put(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, data).unwrap();
    p
}

/// `n`. karede soldan sağa kayan kırmızı kare, mavi zeminde.
fn picture(n: u32) -> RgbaImage {
    RgbaImage::from_fn(64, 48, |x, y| {
        if (n * 6..n * 6 + 16).contains(&x) && (16..32).contains(&y) {
            Rgba([220, 20, 20, 255])
        } else {
            Rgba([20, 40, 200, 255])
        }
    })
}

fn gif(frames: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = GifEncoder::new(&mut out);
    e.set_repeat(Repeat::Infinite).unwrap();
    for n in 0..frames {
        let delay = Delay::from_numer_denom_ms(80, 1);
        e.encode_frame(Frame::from_parts(picture(n), 0, 0, delay))
            .unwrap();
    }
    drop(e);
    out
}

fn webp(frames: u32) -> Vec<u8> {
    let config = webp::WebPConfig::new().unwrap();
    let pictures: Vec<_> = (0..frames).map(picture).collect();
    let mut e = webp::AnimEncoder::new(64, 48, &config);
    for (n, p) in pictures.iter().enumerate() {
        e.add_frame(webp::AnimFrame::from_rgba(p, 64, 48, n as i32 * 80));
    }
    e.encode().to_vec()
}

fn still(f: ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(picture(0))
        .write_to(&mut out, f)
        .unwrap();
    out.into_inner()
}

/// İlk resmi `picture(0)` olan APNG: denetleyiciler ilk veriden önce, öteki kareler `fdAT`'ta.
fn apng(frames: u32) -> Vec<u8> {
    let chunk = |kind: &[u8; 4], body: &[u8]| {
        let named = [&kind[..], body].concat();
        let crc = !named.iter().fold(!0u32, |c, b| {
            (0..8).fold(c ^ u32::from(*b), |c, _| {
                c >> 1 ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
            })
        });
        [
            &(body.len() as u32).to_be_bytes()[..],
            &named,
            &crc.to_be_bytes(),
        ]
        .concat()
    };
    let control = |n: u32| {
        let size = [n, 64, 48, 0, 0].map(u32::to_be_bytes).concat();
        chunk(b"fcTL", &[&size[..], &[0, 8, 0, 100, 0, 0]].concat())
    };
    let png = still(ImageFormat::Png);
    let find = |kind: &[u8]| png.windows(4).position(|w| w == kind).unwrap() - 4;
    let (data, end) = (find(b"IDAT"), find(b"IEND"));
    let mut out = png[..data].to_vec();
    out.extend(chunk(b"acTL", &[frames.to_be_bytes(), [0; 4]].concat()));
    out.extend(control(0));
    out.extend(&png[data..end]);
    for n in 1..frames {
        out.extend(control(2 * n - 1));
        let body = &png[data + 8..end - 4];
        out.extend(chunk(b"fdAT", &[&(2 * n).to_be_bytes()[..], body].concat()));
    }
    out.extend(&png[end..]);
    out
}

/// Tek resimlik AVIF'e eklenmiş kare dizisi (yalnızca kare sayısını söyleyen iz).
fn avis(frames: u32) -> Vec<u8> {
    let bx = |kind: &[u8; 4], body: &[u8]| {
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat()
    };
    let sizes = [[0; 4], [0; 4], frames.to_be_bytes()].concat();
    let track = [b"stsz", b"stbl", b"minf", b"mdia", b"trak", b"moov"];
    let moov = track.iter().fold(sizes, |body, kind| bx(kind, &body));
    [still(ImageFormat::Avif), moov].concat()
}

#[test]
fn only_the_first_frame_is_used_and_the_result_says_so() {
    let d = tempfile::tempdir().unwrap();
    for (from, moving, quiet) in [
        (Format::Gif, gif(4), gif(1)),
        (Format::Webp, webp(4), still(ImageFormat::WebP)),
        (Format::Png, apng(4), apng(1)),
        (Format::Avif, avis(4), avis(1)),
    ] {
        let ext = from.ext();
        let a = put(d.path(), &format!("hareketli.{ext}"), &moving);
        let b = put(d.path(), &format!("duran.{ext}"), &quiet);
        for &(to, _) in targets(from) {
            let out = run(&a, to).unwrap_or_else(|e| panic!("{from:?} → {to:?}: {e}"));
            // GIF'in WebP'si hareketlidir (aşağıda).
            if (from, to) != (Format::Gif, Format::Webp) {
                assert_eq!(out.notes, ["animation"], "{from:?} → {to:?}");
            }
            assert_eq!(out.files.len(), 1);
            assert!(run(&b, to).unwrap().notes.is_empty(), "{from:?} → {to:?}");
        }
        // İlk karede kırmızı kare en soldadır.
        let png = if from == Format::Png {
            Format::Bmp
        } else {
            Format::Png
        };
        let out = run(&a, png).unwrap();
        let img = image::load_from_memory(&fs::read(&out.files[0]).unwrap()).unwrap();
        let [r, _, b, _] = img.to_rgba8().get_pixel(4, 24).0;
        assert!(r > 180 && b < 60, "{from:?}");
    }
}

/// JPEG XL'i kendi çözücüsü söyler; örnekler `fixtures`ta.
#[test]
fn jpeg_xl_says_it_too() {
    let d = tempfile::tempdir().unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, notes) in [("anim.jxl", &["animation"][..]), ("basic.jxl", &[])] {
        fs::copy(from.join(name), d.path().join(name)).unwrap();
        let out = run(&d.path().join(name), Format::Png).unwrap();
        assert_eq!(out.notes, notes, "{name}");
    }
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    let src = d.path().join("anim.jxl");
    let r = compress(
        &src,
        Some(Format::Jpeg),
        50,
        None,
        Duration::from_secs(5),
        &ctl,
    );
    assert_eq!(r, Err(ConvertError::Animated));
}

#[test]
fn compressing_never_turns_a_moving_picture_into_a_still_one() {
    let d = tempfile::tempdir().unwrap();
    for (name, data) in [("a.webp", webp(4)), ("a.png", apng(4)), ("a.avif", avis(4))] {
        let src = put(d.path(), name, &data);
        let cancel = AtomicBool::new(false);
        for to in [None, Some(Format::Jpeg), Some(Format::Webp)] {
            let ctl = Control::new(&cancel, &|_| {});
            let r = compress(&src, to, 60, None, Duration::from_secs(5), &ctl);
            assert_eq!(r, Err(ConvertError::Animated), "{name} {to:?}");
        }
    }
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 3);
}

/// Hareketli GIF, hareketli WebP olur: kareler, süreler, son bekleme, yineleme ve saydamlık aynı.
#[test]
fn an_animated_gif_becomes_an_animated_webp() {
    let d = tempfile::tempdir().unwrap();
    let mut source = pattern(true);
    source[11].1 = 900;
    for (name, repeat, plays) in [("a.gif", Some(Repeat::Infinite), 0), ("b.gif", None, 1)] {
        let src = put(d.path(), name, &gif_from(&source, repeat));
        let out = run(&src, Format::Webp).unwrap();
        assert_eq!((out.files.len(), &out.notes[..]), (1, &[][..]));
        let made = fs::read(&out.files[0]).unwrap();
        // ANIM: arka plan (4), oynatma sayısı (2).
        let anim = made.windows(4).position(|w| w == b"ANIM").unwrap();
        assert_eq!(made[anim + 12..anim + 14], [plays, 0]);
        // ANMF: konum ve boy (12), süre (3), bayraklar.
        let times: Vec<u32> = (0..made.len() - 24)
            .filter(|&i| &made[i..i + 4] == b"ANMF")
            .map(|i| u32::from_le_bytes([made[i + 20], made[i + 21], made[i + 22], 0]))
            .collect();
        assert_eq!(times.iter().sum::<u32>(), 2000, "{times:?}");
        assert_eq!(times[..11], [100; 11]);
        let frames = webp::AnimDecoder::new(&made).decode().unwrap();
        assert_eq!(frames.len(), 12);
        for n in [0, 5, 11] {
            let f = frames.get_frame(n).unwrap();
            let f = RgbaImage::from_raw(200, 150, f.get_image().to_vec()).unwrap();
            // Kırmızı şerit her karede kendi yerinde, saydam bölümler saydam.
            assert!(f.get_pixel(n as u32 * 12 + 15, 100)[0] > 180, "kare {n}");
            assert_eq!(f.get_pixel(195, 5)[3], source[n].0.get_pixel(195, 5)[3]);
        }
    }
    // Hareketsiz GIF: hareketsiz WebP.
    let src = put(d.path(), "c.gif", &gif_from(&pattern(false)[..1], None));
    let made = fs::read(&run(&src, Format::Webp).unwrap().files[0]).unwrap();
    assert!(!made.windows(4).any(|w| w == b"ANIM"));
}

// ------------------------------------------------------------ hareketli GIF'i küçültme

/// Kareleri ve sürelerini (ms) verilen GIF.
fn gif_from(frames: &[(RgbaImage, u32)], repeat: Option<Repeat>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = GifEncoder::new_with_speed(&mut out, 30);
    if let Some(r) = repeat {
        e.set_repeat(r).unwrap();
    }
    for (img, ms) in frames {
        let delay = Delay::from_numer_denom_ms(*ms, 1);
        e.encode_frame(Frame::from_parts(img.clone(), 0, 0, delay))
            .unwrap();
    }
    drop(e);
    out
}

fn frames_of(gif: &[u8]) -> Vec<(RgbaImage, u32)> {
    let d = GifDecoder::new(std::io::Cursor::new(gif)).unwrap();
    let frames = d.into_frames().collect_frames().unwrap();
    frames
        .into_iter()
        .map(|f| {
            let (n, d) = f.delay().numer_denom_ms();
            (f.into_buffer(), n / d)
        })
        .collect()
}

/// Kayan, gürültülü zeminde hareket eden kare: her karede bütün pikseller değişir.
fn film(w: u32, h: u32, frames: u32, ms: u32) -> Vec<(RgbaImage, u32)> {
    let picture = |n: u32| {
        RgbaImage::from_fn(w, h, |x, y| {
            let (px, py) = (n * 7 % (w - 40), h / 3);
            if (px..px + 40).contains(&x) && (py..py + 40).contains(&y) {
                return Rgba([250, 240, 30, 255]);
            }
            let u = x + n * 5;
            let noise = ((u * 7919) ^ (y * 104_729)).wrapping_mul(2_654_435_761) >> 27;
            Rgba([
                (u % 256) as u8 / 2 + noise as u8,
                (y * 255 / h) as u8 / 2 + noise as u8,
                ((u / 3 + y) % 200) as u8 / 2,
                255,
            ])
        })
    };
    (0..frames).map(|n| (picture(n), ms)).collect()
}

fn shrink(src: &Path, to: Option<Format>, limit: u64) -> Result<CompressOutput, ConvertError> {
    let cancel = AtomicBool::new(false);
    let steps = Mutex::new(vec![0.0]);
    let progress = |p: f32| steps.lock().unwrap().push(p);
    let ctl = Control::new(&cancel, &progress);
    let r = compress(src, to, limit, None, Duration::from_secs(20), &ctl);
    let steps = steps.into_inner().unwrap();
    assert!(steps.is_sorted(), "{steps:?}");
    assert!(r.is_err() || steps.last() == Some(&1.0));
    r
}

/// Aynı boya getirilmiş iki resmin ortalama farkı (0–255).
fn difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let small =
        |i: &RgbaImage| image::imageops::resize(i, 40, 30, image::imageops::FilterType::Triangle);
    let (a, b) = (small(a), small(b));
    let sum: u64 = a
        .iter()
        .zip(b.iter())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / a.len() as f64
}

#[test]
fn an_animated_gif_shrinks_and_keeps_moving() {
    let d = tempfile::tempdir().unwrap();
    // Saniyede 25 kare, sonunda uzun bekleme.
    let mut source = film(320, 240, 30, 40);
    source[29].1 = 1500;
    let data = gif_from(&source, Some(Repeat::Infinite));
    let src = put(d.path(), "a.gif", &data);
    let before = data.len() as u64;
    for (share, methods) in [
        (2, &[Method::Frames, Method::FramesResized][..]),
        (6, &[Method::FramesResized]),
        (40, &[Method::FramesResized]),
    ] {
        let limit = before / share;
        let out = shrink(&src, None, limit).unwrap();
        let made = fs::read(&out.file).unwrap();
        assert_eq!((out.before, out.after), (before, made.len() as u64));
        assert!(out.after <= limit, "{} > {limit}", out.after);
        assert!(methods.contains(&out.method), "1/{share}: {:?}", out.method);
        assert!(out.file.extension().unwrap() == "gif");
        let frames = frames_of(&made);
        assert!(frames.len() >= 8, "1/{share}: {} kare", frames.len());
        // Süre, sondaki bekleme, en–boy oranı, sonsuz yineleme aynı.
        let total = |f: &[(RgbaImage, u32)]| f.iter().map(|f| f.1).sum::<u32>();
        assert_eq!(total(&frames), total(&source), "1/{share}");
        assert_eq!(frames.last().unwrap().1, 1500);
        let (w, h) = frames[0].0.dimensions();
        assert!((f64::from(w) / f64::from(h) - 4.0 / 3.0).abs() < 0.05);
        assert!(made.windows(11).any(|b| b == b"NETSCAPE2.0"));
        // İlk ve son kare kaynaktakiler: hareket baştan sona gidiyor.
        for (ours, theirs) in [(0, 0), (frames.len() - 1, 29)] {
            let gap = difference(&frames[ours].0, &source[theirs].0);
            assert!(gap < 14.0, "1/{share}: {gap}");
        }
        assert!(difference(&frames[0].0, &frames[frames.len() - 1].0) > 3.0);
    }
    assert_eq!(fs::read(&src).unwrap(), data);
}

/// Beş renkli, üstünde kırmızı şerit kayan desen; `hole` ile beşte biri saydam.
fn pattern(hole: bool) -> Vec<(RgbaImage, u32)> {
    let picture = |n: u32| {
        RgbaImage::from_fn(200, 150, |x, y| match (x / 10 + y / 10) % 5 {
            _ if (n * 12..n * 12 + 30).contains(&x) && y > 60 => Rgba([230, 30, 30, 255]),
            0 if hole => Rgba([0, 0, 0, 0]),
            k => Rgba([k as u8 * 40, 90, 200, 255]),
        })
    };
    (0..12).map(|n| (picture(n), 100)).collect()
}

#[test]
fn a_gif_with_few_colours_is_repacked_without_loss() {
    let d = tempfile::tempdir().unwrap();
    let source = pattern(false);
    let data = gif_from(&source, Some(Repeat::Infinite));
    let src = put(d.path(), "a.gif", &data);
    let out = shrink(&src, None, data.len() as u64 - 1).unwrap();
    assert_eq!(out.method, Method::Lossless);
    let made = fs::read(&out.file).unwrap();
    assert!(made.len() < data.len() / 2, "{} {}", made.len(), data.len());
    assert!(frames_of(&made) == source);
}

#[test]
fn transparency_and_playing_once_are_kept() {
    let d = tempfile::tempdir().unwrap();
    let source = pattern(true);
    let data = gif_from(&source, None);
    let src = put(d.path(), "a.gif", &data);
    let out = shrink(&src, None, data.len() as u64 / 2).unwrap();
    let made = fs::read(&out.file).unwrap();
    assert!(!made.windows(11).any(|b| b == b"NETSCAPE2.0"));
    let ours = frames_of(&made);
    assert_eq!(ours.iter().map(|f| f.1).sum::<u32>(), 1200);
    let holes = |f: &RgbaImage| {
        f.pixels().filter(|p| p[3] == 0).count() as f64 / f64::from(f.width() * f.height())
    };
    for (n, f) in [(0, 0), (ours.len() - 1, 11)] {
        let (a, b) = (holes(&ours[n].0), holes(&source[f].0));
        assert!((a - b).abs() < 0.05, "{a} {b}");
    }
}

#[test]
fn gifs_that_cannot_or_need_not_shrink() {
    let d = tempfile::tempdir().unwrap();
    let data = gif_from(&film(160, 120, 12, 80), Some(Repeat::Infinite));
    let src = put(d.path(), "a.gif", &data);
    assert_eq!(shrink(&src, None, 1000), Err(ConvertError::CannotReach));
    let size = data.len() as u64;
    assert_eq!(shrink(&src, None, size), Err(ConvertError::AlreadySmall));
    // Hareketsiz bir biçim istenirse durur.
    for to in [Format::Jpeg, Format::Png, Format::Webp] {
        let r = shrink(&src, Some(to), size / 2);
        assert_eq!(r, Err(ConvertError::Animated), "{to:?}");
    }
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);

    // İptal: geriye geçici dosya kalmaz.
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.1 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let ctl = Control::new(&cancel, &progress);
    let r = compress(&src, None, size / 4, None, Duration::from_secs(20), &ctl);
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);

    // Hareketsiz GIF eskisi gibi JPG olur.
    let still = gif_from(&film(160, 120, 1, 80), None);
    let src = put(d.path(), "b.gif", &still);
    let out = shrink(&src, None, still.len() as u64 / 2).unwrap();
    assert_eq!(out.file, d.path().join("b.jpg"));
}
