//! Çok sayfalı TIFF (taranmış belge, faks). Dosyalar testin içinde bayt bayt kurulur.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use image::{DynamicImage, Rgb, RgbImage};
use pf_convert::pdf_pages::info;
use pf_convert::{compress, convert, Control, ConvertError, Options, Output};
use pf_core::Format;

/// Bir IFD: sıkıştırılmamış, tek şeritli resim.
#[derive(Clone)]
struct Page {
    size: (u32, u32),
    /// Örnek başına bit ve piksel başına örnek.
    bits: (u16, u16),
    /// PhotometricInterpretation.
    ink: u16,
    data: Vec<u8>,
    /// Yatay, dikey çözünürlük ve birimi (2 inç, 3 santimetre).
    res: Option<(u32, u32, u16)>,
    /// NewSubfileType.
    kind: u32,
    orientation: u16,
    /// Compression.
    packing: u16,
    /// 256 renklik paletteki tek dolu yer ve rengi.
    palette: Option<(usize, [u8; 3])>,
    /// ExtraSamples: 0 belirsiz, 1 ve 2 saydamlık.
    extra: Option<u16>,
}

impl Page {
    fn new(size: (u32, u32), bits: (u16, u16), ink: u16, data: Vec<u8>) -> Self {
        Page {
            size,
            bits,
            ink,
            data,
            res: None,
            kind: 0,
            orientation: 1,
            packing: 1,
            palette: None,
            extra: None,
        }
    }

    /// Tek renkli sayfa.
    fn plain((w, h): (u32, u32), [r, g, b]: [u8; 3]) -> Self {
        Page::new((w, h), (8, 3), 2, [r, g, b].repeat((w * h) as usize))
    }

    fn res(self, x: u32, y: u32, unit: u16) -> Self {
        Page {
            res: Some((x, y, unit)),
            ..self
        }
    }

    fn kind(self, kind: u32) -> Self {
        Page { kind, ..self }
    }
}

struct Builder {
    big_endian: bool,
    out: Vec<u8>,
    /// Son yazılan "sonraki IFD" alanının yeri.
    link: usize,
}

impl Builder {
    fn new(big_endian: bool) -> Self {
        let magic: &[u8] = if big_endian { b"MM\0*" } else { b"II*\0" };
        Builder {
            big_endian,
            out: [magic, &[0; 4]].concat(),
            link: 4,
        }
    }

    fn u16(&self, v: u16) -> [u8; 2] {
        if self.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }

    fn u32(&self, v: u32) -> [u8; 4] {
        if self.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }

    /// Son halkayı `at`'a bağlar.
    fn join(&mut self, at: u32) {
        let b = self.u32(at);
        self.out[self.link..self.link + 4].copy_from_slice(&b);
    }

    /// Sayfayı zincirin sonuna ekler; IFD'sinin yerini döner.
    fn add(&mut self, p: &Page) -> u32 {
        let strip = self.out.len() as u32;
        self.out.extend(&p.data);
        let depths = self.out.len() as u32;
        for _ in 0..p.bits.1 {
            let b = self.u16(p.bits.0);
            self.out.extend(b);
        }
        let ratios = self.out.len() as u32;
        for v in p.res.map_or([0; 2], |(x, y, _)| [x, y]) {
            let (n, d) = (self.u32(v), self.u32(1));
            self.out.extend(n);
            self.out.extend(d);
        }
        let short = |v: u16| (3u16, 1u32, u32::from(v));
        let long = |v: u32| (4u16, 1u32, v);
        let mut tags = vec![
            (254, long(p.kind)),
            (256, long(p.size.0)),
            (257, long(p.size.1)),
            // Bir ya da iki SHORT yerinde, daha çoğu ayrı yerde durur.
            (
                258,
                match p.bits.1 {
                    1 => short(p.bits.0),
                    2 => (3, 2, u32::from(p.bits.0) * 0x0001_0001),
                    n => (3, u32::from(n), depths),
                },
            ),
            (259, short(p.packing)),
            (262, short(p.ink)),
            (273, long(strip)),
            (274, short(p.orientation)),
            (277, short(p.bits.1)),
            (278, long(p.size.1)),
            (279, long(p.data.len() as u32)),
        ];
        if let Some((_, _, unit)) = p.res {
            tags.extend([
                (282, (5, 1, ratios)),
                (283, (5, 1, ratios + 8)),
                (296, short(unit)),
            ]);
        }
        if let Some((n, color)) = p.palette {
            let at = self.out.len() as u32;
            for c in color {
                for i in 0..256 {
                    let v = self.u16(if i == n { u16::from(c) * 257 } else { 0 });
                    self.out.extend(v);
                }
            }
            tags.push((320, (3, 768, at)));
        }
        if p.bits.1 == 4 && p.ink == 2 {
            tags.push((338, short(2)));
        }
        if let Some(e) = p.extra {
            tags.push((338, short(e)));
        }
        let at = self.out.len() as u32;
        let n = self.u16(tags.len() as u16);
        self.out.extend(n);
        for (tag, (kind, count, value)) in tags {
            let head = [self.u16(tag), self.u16(kind)].concat();
            self.out.extend(head);
            let count = self.u32(count);
            self.out.extend(count);
            // Yerinde yazılan SHORT, dört baytın ilk ikisindedir.
            let value = match kind {
                3 if count == self.u32(1) => [self.u16(value as u16), [0; 2]].concat(),
                _ => self.u32(value).to_vec(),
            };
            self.out.extend(value);
        }
        self.join(at);
        self.link = self.out.len();
        self.out.extend([0; 4]);
        at
    }
}

fn tiff(pages: &[Page]) -> Vec<u8> {
    tiff_in(false, pages)
}

fn tiff_in(big_endian: bool, pages: &[Page]) -> Vec<u8> {
    let mut b = Builder::new(big_endian);
    for p in pages {
        b.add(p);
    }
    b.out
}

fn put(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, data).unwrap();
    p
}

fn run(src: &Path, to: Format) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    convert(src, to, &Options::default(), &ctl)
}

fn names(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let mut v: Vec<String> = entries
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn open(p: &Path) -> DynamicImage {
    image::load_from_memory(&fs::read(p).unwrap()).unwrap()
}

/// Ortadaki piksel.
fn middle(p: &Path) -> [u8; 3] {
    let img = open(p).to_rgb8();
    img.get_pixel(img.width() / 2, img.height() / 2).0
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

/// PDF'in sayfa boyları (punto, yuvarlanmış).
fn paper(pdf: &Path) -> Vec<(i32, i32)> {
    let pages = info(pdf).unwrap().pages;
    pages
        .iter()
        .map(|p| (p.width.round() as i32, p.height.round() as i32))
        .collect()
}

const RED: [u8; 3] = [200, 10, 10];
const GREEN: [u8; 3] = [10, 160, 20];
const BLUE: [u8; 3] = [20, 30, 220];

/// Her tür sayfa bir arada: 1 bit faks, gri, RGB, CMYK, 16 bit, saydam; önizleme ve maske araya girer.
fn mixed() -> Vec<Page> {
    // Sol yarısı siyah (0), sağ yarısı beyaz faks; satırlar 2 kat seyrek (204×102 dpi).
    let fax = [[0u8; 16], [0xFF; 16]].concat().repeat(40);
    let sixteen: Vec<u8> = (0..60 * 40).flat_map(|_| 0x8000u16.to_le_bytes()).collect();
    vec![
        Page::new((256, 40), (1, 1), 1, fax).res(204, 102, 2),
        Page::plain((16, 8), RED).kind(1),
        Page::new((300, 150), (8, 1), 1, vec![90; 300 * 150]).res(300, 300, 2),
        Page::new((8, 8), (1, 1), 4, vec![0xFF; 8]).kind(4),
        Page::plain((100, 200), BLUE).res(100, 100, 3),
        Page::new((60, 30), (8, 4), 5, [255, 255, 0, 0].repeat(60 * 30)).res(72, 72, 2),
        Page::new((60, 40), (16, 1), 1, sixteen),
        Page::new((40, 40), (8, 4), 2, [0, 160, 0, 0].repeat(40 * 40)),
    ]
}

#[test]
fn every_page_lands_in_one_pdf_in_order_and_at_its_own_size() {
    let d = tempfile::tempdir().unwrap();
    let data = tiff(&mixed());
    let src = put(d.path(), "tarama.tif", &data);
    let out = run(&src, Format::Pdf).unwrap();
    assert_eq!(out.files, [d.path().join("tarama.pdf")]);
    assert_eq!((out.dir, out.notes), (None, vec![]));
    assert_eq!(fs::read(&src).unwrap(), data, "kaynak değişmemeli");
    assert_eq!(names(d.path()), ["tarama.pdf", "tarama.tif"]);
    // Çözünürlüğü yazılı sayfa gerçek boyunda, yazılı olmayan 96 dpi.
    assert_eq!(
        paper(&out.files[0]),
        [(90, 28), (72, 36), (28, 57), (60, 30), (45, 30), (30, 30)]
    );

    let pngs = run(&out.files[0], Format::Png).unwrap().files;
    let fax = open(&pngs[0]).to_rgb8();
    let (w, h) = fax.dimensions();
    assert_eq!(fax.get_pixel(w / 4, h / 2).0, [0; 3]);
    assert_eq!(fax.get_pixel(w * 3 / 4, h / 2).0, [255; 3]);
    for (png, color) in pngs[1..].iter().zip([
        [90; 3],
        BLUE,
        // CMYK: camgöbeği ve macenta tam, yani mavi.
        [0, 0, 255],
        [128; 3],
        // Bütünüyle saydam sayfa beyaz kâğıt gösterir.
        [255; 3],
    ]) {
        assert!(near(middle(png), color), "{png:?}: {:?}", middle(png));
    }
}

#[test]
fn pictures_go_to_a_folder_like_the_pages_of_a_pdf() {
    let d = tempfile::tempdir().unwrap();
    for big_endian in [false, true] {
        let pages = [
            // Verisi `C` ile başlayan dosya da TIFF olarak tanınır (`pf_core::detect`).
            Page::plain((30, 20), [0x43, 10, 10]),
            Page::plain((20, 30), GREEN).kind(2),
            Page::plain((25, 25), BLUE),
        ];
        let src = put(d.path(), "belge.tif", &tiff_in(big_endian, &pages));
        for to in [Format::Png, Format::Jpeg, Format::Webp, Format::Bmp] {
            let out = run(&src, to).unwrap();
            let dir = out.dir.expect("klasör");
            let want: Vec<_> = (1..=3)
                .map(|n| dir.join(format!("belge-0{n}.{}", to.ext())))
                .collect();
            assert_eq!(out.files, want);
            assert!(out.notes.is_empty());
            for (file, (color, size)) in want.iter().zip([
                ([0x43, 10, 10], (30, 20)),
                (GREEN, (20, 30)),
                (BLUE, (25, 25)),
            ]) {
                let img = open(file);
                assert_eq!((img.width(), img.height()), size);
                assert!(near(middle(file), color), "{file:?}");
            }
        }
    }
    // Aynı adlı klasörün üzerine yazılmaz.
    let dirs: Vec<_> = names(d.path());
    assert_eq!(dirs.len(), 9);
    assert!(dirs.contains(&"belge".into()) && dirs.contains(&"belge (7)".into()));
}

/// Tek sayfalı dosyanın sonucu değişmedi: aynı pikselli PNG'ninkiyle bayt bayt aynı (çözünürlüğü yazılı
/// değilse); arkasındaki önizleme ve maske bir şey değiştirmez.
#[test]
fn a_single_page_gives_the_same_bytes_as_before() {
    let d = tempfile::tempdir().unwrap();
    let img = RgbImage::from_fn(50, 40, |x, y| Rgb([x as u8 * 5, y as u8 * 6, 77]));
    let page = Page::new((50, 40), (8, 3), 2, img.as_raw().clone());
    let thumb = Page::plain((8, 8), RED).kind(1);
    let mask = Page::new((8, 8), (1, 1), 4, vec![0; 8]);
    img.save(d.path().join("a.png")).unwrap();
    for (name, pages) in [
        ("b", vec![page.clone()]),
        ("c", vec![page.clone(), thumb.clone(), mask]),
        // Önizlemesi başta duran dosyada da asıl resim çevrilir.
        ("d", vec![thumb.clone(), page]),
    ] {
        let src = put(d.path(), &format!("{name}.tif"), &tiff(&pages));
        for to in [Format::Pdf, Format::Jpeg, Format::Webp] {
            let want = run(&d.path().join("a.png"), to).unwrap().files.remove(0);
            let out = run(&src, to).unwrap();
            assert_eq!((out.dir, out.notes), (None, vec![]), "{name}");
            assert_eq!(out.files, [d.path().join(format!("{name}.{}", to.ext()))]);
            assert!(fs::read(&out.files[0]).unwrap() == fs::read(&want).unwrap());
        }
    }
    // Yalnız önizlemesi olan dosyada eldeki tek resim odur.
    let src = put(d.path(), "e.tif", &tiff(&[thumb]));
    let png = run(&src, Format::Png).unwrap();
    assert!(near(middle(&png.files[0]), RED));
}

/// 300 dpi taranmış tek A4 sayfa, PDF'te 65 × 93 cm değil A4 olur.
#[test]
fn a_single_scanned_page_keeps_its_paper_size() {
    let d = tempfile::tempdir().unwrap();
    let page = || Page::plain((300, 150), BLUE);
    for (page, size) in [
        (page().res(300, 300, 2), (72, 36)),
        (page().res(118, 118, 3), (72, 36)),
        (page(), (225, 113)),
    ] {
        let src = put(d.path(), "tek.tif", &tiff(&[page]));
        let out = run(&src, Format::Pdf).unwrap();
        assert_eq!(paper(&out.files[0]), [size]);
        fs::remove_file(&out.files[0]).unwrap();
    }
}

/// `image`'in okuyamadığı türler paketlenen ffmpeg'le (`PF_FFMPEG`) okunur: G3 faks ve paletli sayfa.
#[test]
fn fax_and_palette_pages_are_read_too() {
    let d = tempfile::tempdir().unwrap();
    // 16×8 sayfa, her satırda 8 beyaz + 8 siyah: G3'te beyaz 8 `10011`, siyah 8 `000101`; satırlar bayta hizalı.
    let g3 = [0b1001_1000u8, 0b1010_0000].repeat(8);
    let mut fax = Page::new((16, 8), (1, 1), 0, g3).res(100, 100, 2);
    fax.packing = 2;
    // 256 renklik palet: 5 numara yeşil.
    let mut palette = Page::new((40, 20), (8, 1), 3, vec![5; 800]).res(100, 100, 2);
    palette.palette = Some((5, GREEN));
    palette.orientation = 6;
    let pages = [fax.clone(), palette.clone(), Page::plain((30, 30), BLUE)];
    let src = put(d.path(), "a.tif", &tiff(&pages));
    let out = run(&src, Format::Png).unwrap();
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    let img = open(&out.files[0]).to_luma8();
    assert_eq!(img.dimensions(), (16, 8));
    assert!(img
        .enumerate_pixels()
        .all(|(x, _, p)| p[0] == if x < 8 { 255 } else { 0 }));
    let img = open(&out.files[1]);
    assert_eq!((img.width(), img.height()), (20, 40), "yön uygulanmalı");
    assert!(near(middle(&out.files[1]), GREEN));
    let pdf = run(&src, Format::Pdf).unwrap().files.remove(0);
    assert_eq!(paper(&pdf), [(12, 6), (14, 29), (23, 23)]);
    // Tek sayfalı olanlar da; küçültme de.
    for page in [fax, palette] {
        let src = put(d.path(), "b.tif", &tiff(&[page]));
        assert!(run(&src, Format::Jpeg).unwrap().notes.is_empty());
        let cancel = AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        let time = Duration::from_secs(5);
        compress(&src, Some(Format::Jpeg), 3000, None, time, &ctl).unwrap();
    }
}

/// Saydamlığı olan gri sayfa: sol yarısı opak, sağ yarısı saydam. 0'ın beyaz olduğu resimde ffmpeg
/// saydamlığı da ters çevirir; ne olduğu yazılmamış ikinci örnek saydamlık değildir.
#[test]
fn grey_pages_with_transparency_are_read() {
    let d = tempfile::tempdir().unwrap();
    let grey = |bits: u16, ink: u16, extra: Option<u16>| {
        let value = if ink == 0 { 255 - 90 } else { 90 };
        let alpha = |i: usize| if i % 40 < 20 { 255 } else { 0 };
        let sample = |v: u8| vec![v; usize::from(bits / 8)];
        let data = (0..40 * 20).flat_map(|i| [sample(value), sample(alpha(i))].concat());
        Page {
            extra,
            ..Page::new((40, 20), (bits, 2), ink, data.collect())
        }
    };
    for big_endian in [false, true] {
        for (bits, ink, extra, right) in [
            (8, 1, Some(2), 0),
            (8, 0, Some(2), 0),
            (16, 1, Some(1), 0),
            (16, 0, Some(2), 0),
            (8, 1, Some(0), 255),
            (16, 1, None, 255),
        ] {
            let page = grey(bits, ink, extra);
            let src = put(d.path(), "la.tif", &tiff_in(big_endian, &[page]));
            let out = run(&src, Format::Png).unwrap();
            assert!(out.notes.is_empty());
            let img = open(&out.files[0]).to_rgba8();
            let got = [img.get_pixel(5, 5).0, img.get_pixel(30, 5).0];
            let want = [[90, 90, 90, 255], [90, 90, 90, right]];
            assert_eq!(got, want, "{big_endian} {bits} {ink} {extra:?}");
            fs::remove_file(&out.files[0]).unwrap();
            // Kâğıda çevrilince de açılır.
            let pdf = run(&src, Format::Pdf).unwrap().files.remove(0);
            assert_eq!(paper(&pdf), [(30, 15)]);
            fs::remove_file(pdf).unwrap();
        }
    }
}

#[test]
fn turned_pages_keep_their_paper_size() {
    let d = tempfile::tempdir().unwrap();
    // Yan taranmış (yön 6) 200×100 dpi sayfa: dik durunca 1 × 2 inç.
    let mut side = Page::plain((400, 100), RED).res(200, 100, 2);
    side.orientation = 6;
    let src = put(
        d.path(),
        "a.tif",
        &tiff(&[side, Page::plain((96, 96), BLUE)]),
    );
    let out = run(&src, Format::Pdf).unwrap();
    assert_eq!(paper(&out.files[0]), [(72, 144), (72, 72)]);
}

#[test]
fn unusable_resolutions_fall_back_to_the_screen_size() {
    let d = tempfile::tempdir().unwrap();
    let page = |x, y, unit| Page::plain((96, 48), RED).res(x, y, unit);
    let src = put(
        d.path(),
        "a.tif",
        &tiff(&[
            page(1, 1, 2),
            page(0, 300, 2),
            page(300, 72_000, 2),
            // Birimsiz: yalnız en–boy oranı.
            page(2, 1, 1),
            page(4_294_967_295, 4_294_967_295, 3),
        ]),
    );
    let out = run(&src, Format::Pdf).unwrap();
    assert_eq!(
        paper(&out.files[0]),
        [(72, 36), (72, 36), (72, 36), (72, 72), (72, 36)]
    );
}

#[test]
fn compressing_many_pages_stops_instead_of_keeping_one() {
    let d = tempfile::tempdir().unwrap();
    let two = [Page::plain((40, 40), RED), Page::plain((40, 40), BLUE)];
    let src = put(d.path(), "a.tif", &tiff(&two));
    let cancel = AtomicBool::new(false);
    let shrink = |src: &Path, to| {
        let ctl = Control::new(&cancel, &|_| {});
        compress(src, to, 3000, None, Duration::from_secs(5), &ctl)
    };
    for to in [Format::Jpeg, Format::Png] {
        let e = shrink(&src, Some(to)).unwrap_err();
        assert_eq!((e.code(), names(d.path()).len()), ("manyPages", 1));
    }
    // Arkadaki sayfa okunamıyorsa da: kesik dosya.
    let whole = tiff(&two);
    let src = put(d.path(), "a.tif", &whole[..whole.len() - 200]);
    let e = shrink(&src, Some(Format::Jpeg)).unwrap_err();
    assert_eq!(e.code(), "manyPages");
    // Önizlemeli tek sayfa küçülür; önizleme başta olsa da asıl resim alınır.
    let thumb = Page::plain((8, 8), BLUE).kind(1);
    for (name, pages) in [
        ("b", [two[0].clone(), thumb.clone()]),
        ("c", [thumb, two[0].clone()]),
    ] {
        let src = put(d.path(), &format!("{name}.tif"), &tiff(&pages));
        let out = shrink(&src, Some(Format::Jpeg)).unwrap();
        assert!(out.after <= 3000);
        assert!(near(middle(&out.file), RED), "{name}");
        assert_eq!(open(&out.file).width(), 40);
    }
}

#[test]
fn unreadable_pages_are_reported_not_hidden() {
    let d = tempfile::tempdir().unwrap();
    // İkinci sayfanın verisi dosyanın dışında.
    let mut b = Builder::new(false);
    b.add(&Page::plain((30, 30), RED));
    let at = b.add(&Page::plain((30, 30), GREEN)) as usize;
    b.add(&Page::plain((30, 30), BLUE));
    let mut broken = b.out.clone();
    for e in (at + 2..).step_by(12).take(11) {
        if broken[e..e + 2] == 273u16.to_le_bytes() {
            broken[e + 8..e + 12].copy_from_slice(&0xFFFF_FF00u32.to_le_bytes());
        }
    }
    let src = put(d.path(), "a.tif", &broken);
    let out = run(&src, Format::Png).unwrap();
    assert_eq!(out.notes, ["damaged"]);
    let dir = out.dir.unwrap();
    // Numaralar kaynaktaki sayfa numaralarıdır: eksik olan görünür.
    assert_eq!(names(&dir), ["a-01.png", "a-03.png"]);
    assert!(near(middle(&out.files[1]), BLUE));
    let pdf = run(&src, Format::Pdf).unwrap();
    assert_eq!(
        (pdf.notes, paper(&pdf.files[0]).len()),
        (vec!["damaged"], 2)
    );

    // Kesik dosya: son sayfa yok.
    let cut = put(d.path(), "b.tif", &b.out[..b.out.len() - 300]);
    let out = run(&cut, Format::Pdf).unwrap();
    assert_eq!(
        (out.notes, paper(&out.files[0]).len()),
        (vec!["damaged"], 2)
    );
}

#[test]
fn nothing_is_left_when_no_page_can_be_read() {
    let d = tempfile::tempdir().unwrap();
    let mut data = tiff(&[Page::plain((30, 30), RED), Page::plain((30, 30), BLUE)]);
    // 7 bitlik örnek: hiçbir sayfa çözülemez.
    let bits = 8u16.to_le_bytes().repeat(3);
    for i in 0..data.len() - 6 {
        if data[i..i + 6] == bits {
            data[i] = 7;
            data[i + 2] = 7;
            data[i + 4] = 7;
        }
    }
    let src = put(d.path(), "a.tif", &data);
    for to in [Format::Png, Format::Pdf] {
        assert_eq!(run(&src, to), Err(ConvertError::Decode));
        assert_eq!(names(d.path()), ["a.tif"]);
    }
}

#[test]
fn endless_and_cyclic_chains_end() {
    let d = tempfile::tempdir().unwrap();
    // Son sayfa ilkine dönüyor: her sayfa bir kez.
    let mut b = Builder::new(false);
    let first = b.add(&Page::plain((20, 20), RED));
    b.add(&Page::plain((20, 20), BLUE));
    b.join(first);
    let src = put(d.path(), "dongu.tif", &b.out);
    let out = run(&src, Format::Pdf).unwrap();
    assert_eq!((out.notes, paper(&out.files[0]).len()), (vec![], 2));

    // Kendini gösteren tek sayfa.
    let mut b = Builder::new(true);
    let at = b.add(&Page::plain((20, 20), RED));
    b.join(at);
    let src = put(d.path(), "kendi.tif", &b.out);
    assert_eq!(run(&src, Format::Png).unwrap().dir, None);

    // Aynı veriyi gösteren 100.001 sayfa.
    let mut b = Builder::new(false);
    let start = b.add(&Page::plain((2, 2), RED)) as usize;
    let ifd = b.out[start..].to_vec();
    for _ in 0..100_000 {
        let at = b.out.len() as u32;
        b.join(at);
        b.out.extend(&ifd);
        b.link = b.out.len() - 4;
    }
    let src = put(d.path(), "sonsuz.tif", &b.out);
    assert_eq!(run(&src, Format::Pdf), Err(ConvertError::TooLarge));

    // Zincir görüntü verisinin ortasını gösteriyor: orada sayfa yok, okunan sayfa çıkar.
    let mut b = Builder::new(false);
    b.add(&Page::plain((20, 20), RED));
    b.join(9);
    let src = put(d.path(), "cop.tif", &b.out);
    let out = run(&src, Format::Pdf).unwrap();
    assert_eq!((out.dir, out.notes), (None, vec!["damaged"]));
}

#[test]
fn cancelling_leaves_neither_folder_nor_temporary_file() {
    let d = tempfile::tempdir().unwrap();
    let pages: Vec<_> = (0..5).map(|_| Page::plain((40, 40), GREEN)).collect();
    let src = put(d.path(), "a.tif", &tiff(&pages));
    for to in [Format::Png, Format::Pdf] {
        let cancel = AtomicBool::new(false);
        let steps = std::sync::Mutex::new(Vec::new());
        let progress = |p: f32| {
            steps.lock().unwrap().push(p);
            if p > 0.3 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let made = std::sync::Mutex::new(Vec::new());
        let on_dir = |p: &Path| made.lock().unwrap().push(p.to_path_buf());
        let ctl = Control {
            dir_created: &on_dir,
            ..Control::new(&cancel, &progress)
        };
        let r = convert(&src, to, &Options::default(), &ctl);
        assert_eq!(r, Err(ConvertError::Cancelled));
        assert_eq!(names(d.path()), ["a.tif"], "{to:?}");
        // Klasör bildirildi (öldürülen işçinin arkası temizlenebilsin diye); PDF'te klasör yok.
        assert_eq!(made.lock().unwrap().len(), usize::from(to == Format::Png));
        let steps = steps.into_inner().unwrap();
        assert!(steps.is_sorted() && steps.last() < Some(&0.6), "{steps:?}");
    }
}
