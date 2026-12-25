//! DrawingML: Word ve Excel'in ortak çizim dili. Şekil, dolgu, çizgi, şekil içi yazı ve grafikler
//! burada Typst koduna çevrilir. Bütün konumlar punto, köken sol üst.

pub(crate) mod budget;
pub(crate) mod chart;
mod codepage;
pub(crate) mod color;
mod date;
mod diagram;
mod effect;
mod emfplus;
pub(crate) mod geometry;
mod mask;
pub(crate) mod metafile;
pub(crate) mod paint;
mod shadow;
pub(crate) mod shape;
pub(crate) mod slim;
mod symbols;
mod table;
pub(crate) mod text;
pub(crate) mod theme;
pub(crate) mod vector;
mod warp;

use std::collections::HashMap;
use std::io::Cursor;

use image::{ImageFormat, ImageReader};
use typst::foundations::Bytes;
use typst::visualize::SvgImage;

use crate::package::Package;
use crate::typeset::{self, lit, map_font, pt, Fonts, Images};
use crate::xlsx::styles::Palette;
use crate::xml::real;
use crate::{Locale, OfficeError};

pub(crate) const EMU: f64 = 12_700.0;
/// Kâğıdın ve çizimin en uzun kenarı, punto: PDF sayfasının sınırı (5 metre).
pub(crate) const MAX_SIDE: f64 = 14_400.0;

pub(crate) fn emu(v: Option<&str>) -> Option<f64> {
    emu_number(v?)
}

/// EMU → punto. "strict" dosyalar birimli de yazar: `2.54cm`.
pub(crate) fn emu_number(v: &str) -> Option<f64> {
    if let Some(n) = real(v) {
        return Some(n / EMU);
    }
    [
        ("cm", 28.3465),
        ("mm", 2.83465),
        ("in", 72.0),
        ("pt", 1.0),
        ("pc", 12.0),
        ("pi", 12.0),
    ]
    .iter()
    .find_map(|(unit, k)| Some(real(v.trim().strip_suffix(unit)?)? * k))
}

/// Yüzde → oran: binde bir yazılır (`50000`), "strict" dosyalarda `50%`.
pub(crate) fn percent(v: &str) -> Option<f64> {
    match v.trim().strip_suffix('%') {
        Some(n) => Some(real(n)? / 100.0),
        None => Some(real(v)? / 1e5),
    }
}

/// Çizim için gereken belge bilgisi.
#[derive(Clone, Copy)]
pub(crate) struct Kit<'a> {
    pub palette: &'a Palette,
    pub fonts: &'a Fonts,
    pub locale: Locale,
    /// Kayıtlı değeri olmayan grafik verisini hücrelerden okur (`Sayfa!$A$1:$A$5`).
    pub cells: Option<Lookup<'a>>,
}

pub(crate) type Lookup<'a> = &'a dyn Fn(&str) -> Vec<(usize, String)>;

/// Yazının bağlandığı nokta.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum At {
    Left,
    Center,
    Right,
}

/// Tek satır yazı biçimi.
#[derive(Clone, Debug)]
pub(crate) struct Type {
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub color: String,
    pub family: String,
}

impl Type {
    pub fn code(&self, text: &str, fonts: &Fonts) -> String {
        let (family, _) = map_font(&self.family, fonts);
        let color = crate::typeset::rgb(&self.color).unwrap_or("black".into());
        format!(
            "text(font: ({}, \"DejaVu Sans\"), size: {}, fill: {color}{}{}, {})",
            lit(&family),
            pt(self.size),
            if self.bold { ", weight: \"bold\"" } else { "" },
            if self.italic {
                ", style: \"italic\""
            } else {
                ""
            },
            lit(text)
        )
    }
}

/// `(x, y)`: yazının yatayda `at` noktası, düşeyde ortası; yazı bu nokta çevresinde döner.
pub(crate) fn label(x: f64, y: f64, at: At, turn: f64, code: &str) -> String {
    const W: f64 = 2000.0;
    const H: f64 = 200.0;
    let (dx, align) = match at {
        At::Left => (0.0, "left"),
        At::Center => (W / 2.0, "center"),
        At::Right => (W, "right"),
    };
    let body = |dx: f64, dy: f64| {
        format!(
            "place(top + left, dx: {}, dy: {}, box(width: {}, height: {}, align({align} + horizon, {code})))",
            pt(dx),
            pt(dy),
            pt(W),
            pt(H)
        )
    };
    if turn == 0.0 {
        return format!("#{}", body(x - dx, y - H / 2.0));
    }
    // Dönme noktası kutunun kendi köşesidir: sayfadan geniş kutunun ortası şaşar.
    format!(
        "#place(top + left, dx: {}, dy: {}, rotate({turn:.1}deg, origin: top + left, {}))",
        pt(x),
        pt(y),
        body(-dx, -H / 2.0)
    )
}

/// Paketteki resmi belleğe alır; motorun gördüğü adı döndürür. Aynı resim bir kez alınır.
pub(crate) fn load_image(
    pkg: &Package,
    target: &str,
    images: &mut Images,
    names: &mut HashMap<String, Option<String>>,
) -> Result<Option<String>, OfficeError> {
    load(pkg, target, images, names, false)
}

/// PDF'e konacak resim: çizimin varsa PDF olan aslı, yoksa [`load_image`]in verdiği.
pub(crate) fn load_picture(
    pkg: &Package,
    target: &str,
    images: &mut Images,
    names: &mut HashMap<String, Option<String>>,
) -> Result<Option<String>, OfficeError> {
    load(pkg, target, images, names, true)
}

fn load(
    pkg: &Package,
    target: &str,
    images: &mut Images,
    names: &mut HashMap<String, Option<String>>,
    pdf: bool,
) -> Result<Option<String>, OfficeError> {
    if let Some(n) = names.get(target) {
        return Ok(n.clone());
    }
    let name = pkg.read(target)?.and_then(|bytes| {
        if let Some(own) = metafile::inner_pdf(&bytes).filter(|_| pdf) {
            let name = format!("i{}.pdf", images.len());
            let own = Bytes::new(unturned(own));
            if fits(&name, &own) {
                images.insert(name.clone(), own);
                return Some(name);
            }
        }
        if let Some(svg) = metafile::to_svg(&bytes, &pkg.budget) {
            let name = format!("i{}.svg", images.len());
            images.insert(name.clone(), Bytes::new(svg.into_bytes()));
            return Some(name);
        }
        if let Some((svg, _)) = vector::clean(&bytes) {
            let name = format!("i{}.svg", images.len());
            images.insert(name.clone(), Bytes::new(svg.into_bytes()));
            return Some(name);
        }
        let mut r = ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?;
        let ext = match r.format()? {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Gif => "gif",
            ImageFormat::WebP => "webp",
            // Dizgi motorunun tanımadığı biçim PNG'ye çevrilir.
            ImageFormat::Bmp | ImageFormat::Tiff => {
                r.limits(image::Limits::default());
                let mut out = Cursor::new(vec![]);
                r.decode().ok()?.write_to(&mut out, ImageFormat::Png).ok()?;
                let name = format!("i{}.png", images.len());
                images.insert(name.clone(), Bytes::new(out.into_inner()));
                return Some(name);
            }
            _ => return None,
        };
        // Varsayılan bellek sınırı (512 MB) dev resimleri de keser.
        r.limits(image::Limits::default());
        r.decode().ok()?;
        let name = format!("i{}.{ext}", images.len());
        images.insert(name.clone(), Bytes::new(strip(bytes)));
        Some(name)
    });
    names.insert(target.to_owned(), name.clone());
    Ok(name)
}

/// PDF'in sayfa dönüşünü siler: Office onu uygulamaz, dönüşü resmin kendi çerçevesine yazar. Baytların
/// yeri değişmez.
fn unturned(pdf: &[u8]) -> Vec<u8> {
    const KEY: &[u8] = b"/Rotate ";
    let mut out = pdf.to_vec();
    let mut i = 0;
    while let Some(at) = out[i..].windows(KEY.len()).position(|w| w == KEY) {
        i += at + KEY.len();
        let digits = out[i..].iter().take_while(|b| b.is_ascii_digit()).count();
        if (1..4).contains(&digits) {
            out[i..i + digits].fill(b' ');
            out[i + digits - 1] = b'0';
        }
    }
    out
}

/// Motorun sayfaya koyabildiği PDF mi.
fn fits(name: &str, pdf: &Bytes) -> bool {
    let images = Images::from([(name.to_owned(), pdf.clone())]);
    let code = format!("#image(\"{name}\", width: 50pt, height: 50pt, fit: \"stretch\")");
    typeset::works(code, &Fonts::from_data([]), &images)
}

/// Fotoğrafın konum, cihaz ve tarih bilgisini atar; görüntü verisi ve renk profili aynı kalır.
/// Tanınmayan yapıda dosya olduğu gibi döner.
fn strip(bytes: Vec<u8>) -> Vec<u8> {
    let clean = if bytes.starts_with(&[0xFF, 0xD8]) {
        strip_jpeg(&bytes)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        strip_png(&bytes)
    } else {
        None
    };
    clean.unwrap_or(bytes)
}

fn strip_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0xFF, 0xD8];
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        let kind = *b.get(i + 1)?;
        if kind == 0xFF {
            // Dolgu baytı.
            i += 1;
            continue;
        }
        if kind == 0xD9 {
            // Gerçek bitiş; sonrası (telefonların eklediği ikinci resim) alınmaz.
            out.extend([0xFF, 0xD9]);
            return Some(out);
        }
        let len = usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
        let part = b.get(i..i + 2 + len).filter(|_| len >= 2)?;
        // Kalanlar: JFIF, renk profili ve Adobe renk bilgisi.
        let keep = match kind {
            0xE0 | 0xEE => true,
            0xE2 => part[4..].starts_with(b"ICC_PROFILE\0"),
            0xE1..=0xEF | 0xFE => false,
            _ => true,
        };
        if keep {
            out.extend_from_slice(part);
        }
        i += 2 + len;
        if kind == 0xDA {
            // Sıkıştırılmış veri: `FF 00` ve yeniden başlatma işaretleri verinin parçasıdır.
            let from = i;
            while !(*b.get(i)? == 0xFF && !matches!(*b.get(i + 1)?, 0x00 | 0xD0..=0xD7 | 0xFF)) {
                i += 1;
            }
            out.extend_from_slice(&b[from..i]);
        }
    }
}

fn strip_png(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b[..8].to_vec();
    let mut i = 8;
    loop {
        let len = u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize;
        let kind = b.get(i + 4..i + 8)?;
        let part = b.get(i..i.checked_add(len)?.checked_add(12)?)?;
        if !matches!(kind, b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") {
            out.extend_from_slice(part);
        }
        if kind == b"IEND" {
            return Some(out);
        }
        i += len + 12;
    }
}

/// Bellekteki resmin piksel boyutu.
pub(crate) fn image_size(images: &Images, name: &str) -> Option<(f64, f64)> {
    if name.ends_with(".svg") {
        let svg = SvgImage::new(images.get(name)?.clone()).ok()?;
        return Some((svg.width(), svg.height()));
    }
    let r = ImageReader::new(Cursor::new(images.get(name)?.as_slice()))
        .with_guessed_format()
        .ok()?;
    let (w, h) = r.into_dimensions().ok()?;
    Some((f64::from(w), f64::from(h)))
}

/// Resmin doğal boyutu, punto: dosyada yazılı çözünürlükle, yoksa 96 nokta/inç.
fn image_points(images: &Images, name: &str) -> Option<(f64, f64)> {
    let (w, h) = image_size(images, name)?;
    let b = images.get(name)?.as_slice();
    let be = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let dpi = if b.starts_with(b"\x89PNG") {
        let i = b.windows(4).take(4096).position(|w| w == b"pHYs");
        i.filter(|i| b.get(i + 12) == Some(&1))
            .and_then(|i| be(i + 4))
            .map(|v| f64::from(v) * 0.0254)
    } else if b.get(6..11) == Some(b"JFIF\0") {
        let v = b
            .get(14..16)
            .map(|v| f64::from(u16::from_be_bytes([v[0], v[1]])));
        match b.get(13) {
            Some(1) => v,
            Some(2) => v.map(|v| v * 2.54),
            _ => None,
        }
    } else {
        None
    };
    let k = 72.0 / dpi.filter(|d| (10.0..2400.0).contains(d)).unwrap_or(96.0);
    Some((w * k, h * k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_turn_of_an_embedded_pdf_is_forgotten() {
        let pdf = b"%PDF-1.4 <</Rotate 90 /Type /Page>> <</Rotate 270>> /Rotate x /Rotated 9";
        let made = unturned(pdf);
        assert_eq!(
            made,
            b"%PDF-1.4 <</Rotate  0 /Type /Page>> <</Rotate   0>> /Rotate x /Rotated 9"
        );
    }

    /// Döşenen resmin karosu, dosyada yazılı çözünürlükten bulunur.
    #[test]
    fn a_picture_has_the_size_its_file_says() {
        let made = |format: ImageFormat| {
            let mut out = Cursor::new(vec![]);
            image::RgbImage::new(300, 150)
                .write_to(&mut out, format)
                .unwrap();
            out.into_inner()
        };
        let size = |b: Vec<u8>| {
            let images = Images::from([("a".to_owned(), Bytes::new(b))]);
            let (w, h) = image_points(&images, "a").unwrap();
            (w.round(), h.round())
        };
        // Çözünürlük yazılmamışsa inçte 96 nokta: 300 / 96 × 72.
        let png = made(ImageFormat::Png);
        assert_eq!(size(png.clone()), (225.0, 113.0));
        // Metrede 5906 nokta, inçte 150'dir: 300 / 150 × 72.
        let mut dense = png[..33].to_vec();
        dense.extend(9u32.to_be_bytes());
        dense.extend(b"pHYs");
        dense.extend(5906u32.to_be_bytes());
        dense.extend(5906u32.to_be_bytes());
        dense.push(1);
        dense.extend([0; 4]);
        dense.extend(&png[33..]);
        assert_eq!(size(dense), (144.0, 72.0));
        // JPEG'de birim 1 inç, 2 santimdir (59 nokta/cm = 150 nokta/inç).
        let jpeg = |unit: u8, dots: u16| {
            let mut b = made(ImageFormat::Jpeg);
            assert_eq!(&b[6..11], b"JFIF\0");
            b[13] = unit;
            b[14..16].copy_from_slice(&dots.to_be_bytes());
            b[16..18].copy_from_slice(&dots.to_be_bytes());
            size(b)
        };
        assert_eq!(jpeg(1, 300), (72.0, 36.0));
        assert_eq!(jpeg(2, 59), (144.0, 72.0));
    }

    #[test]
    fn only_a_sound_pdf_is_placed() {
        let page = typeset::layout("#rect()".into(), &Fonts::from_data([]), &Images::new());
        let pdf = typeset::pdf_untagged(&page.unwrap()).unwrap();
        assert!(fits("a.pdf", &Bytes::new(pdf.clone())));
        for broken in [&pdf[..pdf.len() / 2], b"%PDF-1.7", b"%PDF-1.7\n%%EOF"] {
            // Yarım dosya onarılabilir; önemli olan durmadan bir yanıt vermesidir.
            fits("a.pdf", &Bytes::new(broken.to_vec()));
        }
        assert!(!fits("a.pdf", &Bytes::new(b"%PDF-1.7".to_vec())));
    }

    #[test]
    fn photo_details_are_removed() {
        let pixels =
            image::RgbImage::from_fn(9, 7, |x, y| image::Rgb([x as u8 * 20, y as u8 * 30, 90]));
        for format in [ImageFormat::Jpeg, ImageFormat::Png] {
            let mut made = Cursor::new(vec![]);
            pixels.write_to(&mut made, format).unwrap();
            let made = made.into_inner();
            // İlk parçadan önce kişisel bilgi eklenir.
            let secret = b"Exif\0\0GPS-GIZLI1";
            let mut dirty;
            if format == ImageFormat::Jpeg {
                dirty = made[..2].to_vec();
                dirty.extend([0xFF, 0xE1]);
                dirty.extend((secret.len() as u16 + 2).to_be_bytes());
                dirty.extend(secret);
                dirty.extend(&made[2..]);
                // Sondaki ikinci resim, kendi bilgileriyle birlikte gider.
                let second = dirty.clone();
                dirty.extend(second);
            } else {
                dirty = made[..33].to_vec();
                dirty.extend((secret.len() as u32).to_be_bytes());
                dirty.extend(b"tEXt");
                dirty.extend(secret);
                dirty.extend([0; 4]);
                dirty.extend(&made[33..]);
            }
            assert_eq!(strip(dirty), made, "{format:?}");
            // Yarım dosya olduğu gibi kalır, panik olmaz.
            for n in 0..made.len() {
                assert!(strip(made[..n].to_vec()).len() <= n);
            }
        }
    }
}
