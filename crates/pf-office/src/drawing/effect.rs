//! Resim etkileri: saydamlık, gri, iki renk, parlaklık ve karşıtlık, saydam yapılan renk.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use roxmltree::Node;
use typst::foundations::Bytes;
use typst::visualize::SvgImage;

use super::budget::Budget;
use super::color::{color, single, Rgba};
use super::percent;
use super::slim::{fit, write, QUALITY};
use crate::typeset::Images;
use crate::xlsx::styles::Palette;
use crate::xml::NodeExt;

/// Bundan büyük resimlere dokunulmaz.
const MAX_PIXELS: u64 = 40_000_000;
/// Etkisi uygulanmış resmin en çok noktası: tam slaytta 200 dpi'den çoktur.
const MOST: u64 = 6_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Effects {
    /// Örtücülük, 0–1.
    alpha: Option<f64>,
    gray: bool,
    /// Bu eşikten açık olan beyaz, ötekiler siyah.
    threshold: Option<f64>,
    /// Parlaklık ve karşıtlık, -1–1.
    light: Option<(f64, f64)>,
    duo: Option<([f64; 3], [f64; 3])>,
    /// Bu renk saydam olur.
    clear: Option<[u8; 3]>,
}

impl Effects {
    /// `holder`: temanın resminde `phClr`in yerine geçen renk.
    pub fn read(blip: Node, p: &Palette, holder: Option<&Rgba>) -> Self {
        let mut e = Effects::default();
        let rgb = |hex: &str| {
            let v = u32::from_str_radix(hex, 16).unwrap_or(0);
            [16, 8, 0].map(|s| ((v >> s) & 0xFF) as u8)
        };
        for c in blip.children().filter(Node::is_element) {
            match c.local() {
                "alphaModFix" => {
                    let a = c.attr("amt").and_then(percent).unwrap_or(1.0);
                    e.alpha = (a < 0.999).then_some(a.clamp(0.0, 1.0));
                }
                "grayscl" => e.gray = true,
                "biLevel" => {
                    e.threshold = Some(c.attr("thresh").and_then(percent).unwrap_or(0.5));
                }
                "lum" => {
                    let get = |k: &str| c.attr(k).and_then(percent).unwrap_or(0.0).clamp(-1.0, 1.0);
                    let v = (get("bright"), get("contrast"));
                    e.light = (v != (0.0, 0.0)).then_some(v);
                }
                "duotone" => {
                    let mut it = c
                        .children()
                        .filter(Node::is_element)
                        .filter_map(|n| single(n, p, holder));
                    if let (Some(a), Some(b)) = (it.next(), it.next()) {
                        let f = |hex: &str| rgb(hex).map(|v| f64::from(v) / 255.0);
                        e.duo = Some((f(&a.0), f(&b.0)));
                    }
                }
                "clrChange" => {
                    let from = c.kid("clrFrom").and_then(|n| color(n, p, None));
                    let to = c.kid("clrTo").and_then(|n| color(n, p, None));
                    if let (Some(a), Some(b)) = (from, to) {
                        if b.1 < 0.5 {
                            e.clear = Some(rgb(&a.0));
                        }
                    }
                }
                _ => {}
            }
        }
        e
    }

    pub fn is_empty(&self) -> bool {
        *self == Effects::default()
    }

    /// Rengi değiştiren etkiler tek çevirmede: her kanal için kırmızı, yeşil, mavinin payı ve eklenen.
    fn matrix(&self) -> [[f64; 4]; 3] {
        const GRAY: [f64; 3] = [0.2126, 0.7152, 0.0722];
        [0, 1, 2].map(|i| {
            let mut row = [0.0; 4];
            row[i] = 1.0;
            if self.gray {
                row = [GRAY[0], GRAY[1], GRAY[2], 0.0];
            }
            if let Some((x, y)) = &self.duo {
                let d = y[i] - x[i];
                row = [d * GRAY[0], d * GRAY[1], d * GRAY[2], x[i]];
            }
            if let Some((bright, contrast)) = self.light {
                let k = if contrast >= 0.0 {
                    1.0 / (1.0 - contrast).max(0.01)
                } else {
                    1.0 + contrast
                };
                // Parlaklığın yarısı karşıtlıktan önce, yarısı sonra eklenir (PowerPoint).
                let half = 0.5 + bright / 2.0;
                row = row.map(|v| v * k);
                row[3] += (bright / 2.0 - 0.5) * k + half;
            }
            row
        })
    }

    /// Etkileri uygulanmış yeni resmin adı.
    pub fn apply(&self, images: &mut Images, name: &str, budget: &Budget) -> Option<String> {
        let bytes = images.get(name)?.clone();
        if name.ends_with(".svg") {
            let text = std::str::from_utf8(&bytes).ok()?;
            // Çizimde saydam yapılan renk, o renkteki dolgu ve çizgilerdir.
            let cleared = self.clear.map(|[r, g, b]| {
                let own = format!("\"#{r:02x}{g:02x}{b:02x}\"");
                ["fill", "stroke"].iter().fold(text.to_owned(), |t, k| {
                    t.replace(&format!("{k}={own}"), &format!("{k}=\"none\""))
                })
            });
            let text = cleared.as_deref().unwrap_or(text);
            let root = text.find("<svg")?;
            let at = root + text[root..].find('>')? + 1;
            let end = text.rfind("</svg>")?;
            let a = self.alpha.unwrap_or(1.0);
            let paint = if self.gray || self.duo.is_some() || self.light.is_some() {
                let rows = self
                    .matrix()
                    .map(|[r, g, b, plus]| format!("{r:.4} {g:.4} {b:.4} 0 {plus:.4}"));
                format!(
                    "<filter id=\"pf-renk\" color-interpolation-filters=\"sRGB\"><feColorMatrix type=\"matrix\" values=\"{} 0 0 0 1 0\"/></filter><g filter=\"url(#pf-renk)\" ",
                    rows.join(" ")
                )
            } else if a < 1.0 || cleared.is_some() {
                "<g ".to_owned()
            } else {
                return None;
            };
            let made = format!(
                "{}{paint}opacity=\"{a:.3}\">{}</g></svg>",
                &text[..at],
                text.get(at..end)?
            );
            if !budget.drawing(made.len()) {
                budget.cut();
                return None;
            }
            SvgImage::new(Bytes::new(made.clone().into_bytes())).ok()?;
            let new = format!("i{}.svg", images.len());
            images.insert(new.clone(), Bytes::new(made.into_bytes()));
            return Some(new);
        }
        let reader = || {
            let mut r = ImageReader::new(Cursor::new(bytes.as_slice()))
                .with_guessed_format()
                .ok()?;
            r.limits(Limits::default());
            Some(r)
        };
        let (w, h) = reader()?.into_dimensions().ok()?;
        if u64::from(w) * u64::from(h) > MAX_PIXELS {
            return None;
        }
        // Yeniden yazılan resim, yazıcı için gerekenden büyük tutulmaz.
        let most = budget.effect((u64::from(w) * u64::from(h)).min(MOST))?;
        let photo = image::guess_format(&bytes).ok()? == ImageFormat::Jpeg;
        let mut opened = budget.opened.borrow_mut();
        let known = opened.take().filter(|(n, _)| n == name);
        let img = match known {
            Some((_, img)) => img,
            None => fit(reader()?.decode().ok()?, MOST).to_rgba8(),
        };
        let mut img = opened.insert((name.to_owned(), img)).1.clone();
        if u64::from(img.width()) * u64::from(img.height()) > most {
            img = fit(DynamicImage::ImageRgba8(img), most).to_rgba8();
        }
        let matrix = self.matrix();
        for p in img.pixels_mut() {
            let [r, g, b, a] = p.0;
            if let Some(k) = self.clear {
                let near = |x: u8, y: u8| x.abs_diff(y) <= 2;
                if near(r, k[0]) && near(g, k[1]) && near(b, k[2]) {
                    p.0 = [r, g, b, 0];
                    continue;
                }
            }
            let mut c = [r, g, b].map(|v| f64::from(v) / 255.0);
            if let Some(t) = self.threshold {
                let gray = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                c = [if gray >= t { 1.0 } else { 0.0 }; 3];
            }
            c = matrix.map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2] + m[3]);
            let a = f64::from(a) * self.alpha.unwrap_or(1.0);
            let to = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
            p.0 = [
                to(c[0]),
                to(c[1]),
                to(c[2]),
                a.round().clamp(0.0, 255.0) as u8,
            ];
        }
        // Saydamlaşmayan fotoğraf yine fotoğraf olarak yazılır; ötekinin on katı yer tutardı.
        let photo = photo && self.alpha.is_none() && self.clear.is_none();
        let quality = photo.then_some(QUALITY);
        let data = write(&DynamicImage::ImageRgba8(img), quality, None)?;
        let new = format!("i{}.{}", images.len(), if photo { "jpg" } else { "png" });
        images.insert(new.clone(), Bytes::new(data));
        Some(new)
    }
}

/// Resmin bütün noktaları örtücü mü. Çizim (SVG) saydam sayılır.
pub(crate) fn solid(b: &[u8]) -> bool {
    if b.starts_with(&[0xFF, 0xD8]) {
        return true;
    }
    // PNG'nin renk türü saydamlık taşımıyorsa çözmeye gerek yoktur.
    if b.starts_with(b"\x89PNG")
        && matches!(b.get(25), Some(0 | 2 | 3))
        && !b.windows(4).take(4096).any(|w| w == b"tRNS")
    {
        return true;
    }
    let Ok(mut r) = ImageReader::new(Cursor::new(b)).with_guessed_format() else {
        return false;
    };
    r.limits(Limits::default());
    r.decode()
        .is_ok_and(|i| i.to_rgba8().pixels().all(|p| p.0[3] > 250))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    /// PowerPoint'in PDF'inden okunan renkler: `#6666FF` ve `#004880`in çevrilmişi.
    #[test]
    fn light_and_contrast_are_powerpoints() {
        let made = |xml: &str, c: [f64; 3]| {
            let doc = parse(xml).unwrap();
            let e = Effects::read(doc.root_element(), &Palette::default(), None);
            let m = e
                .matrix()
                .map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2] + m[3] * 255.0);
            m.map(|v| v.round().clamp(0.0, 255.0))
        };
        assert_eq!(
            made(
                r#"<b><lum bright="-20000" contrast="40000"/></b>"#,
                [102.0, 102.0, 255.0]
            ),
            [17.0, 17.0, 255.0]
        );
        assert_eq!(
            made(
                r#"<b><lum bright="33000" contrast="87000"/></b>"#,
                [0.0, 72.0, 128.0]
            ),
            [0.0, 66.0, 255.0]
        );
        // Filigran ("washout") ayarı resmi açar ama silmez.
        let faint = made(
            r#"<b><lum bright="70000" contrast="-70000"/></b>"#,
            [0.0, 102.0, 255.0],
        );
        assert_eq!(faint, [205.0, 236.0, 255.0]);
    }

    /// Aynı büyük resim yüz değişik saydamlıkla kullanılınca her biri baştan açılıp işleniyordu.
    #[test]
    fn effects_share_one_limit() {
        let mut photo = Cursor::new(vec![]);
        image::RgbImage::from_pixel(1500, 1400, image::Rgb([200, 40, 40]))
            .write_to(&mut photo, ImageFormat::Jpeg)
            .unwrap();
        let photo = Bytes::new(photo.into_inner());
        let mut images = Images::from([("p.jpg".to_owned(), photo)]);
        // 2,1 milyon noktalık resim: ikincisinde yer azalmıştır, üçüncüye kalmaz.
        let budget = Budget::dull(300_000_000 + 2_000_000);
        let mut size = |a: u32| {
            let xml = format!(r#"<b><alphaModFix amt="{a}"/></b>"#);
            let doc = parse(&xml).unwrap();
            let e = Effects::read(doc.root_element(), &Palette::default(), None);
            let name = e.apply(&mut images, "p.jpg", &budget)?;
            let p = image::load_from_memory(&images[&name]).unwrap().to_rgba8();
            let alpha = p.get_pixel(8, 8).0[3];
            Some((p.width() * p.height() / 100_000, alpha))
        };
        assert_eq!(size(50_000), Some((21, 128)));
        assert_eq!(size(40_000), Some((14, 102)));
        // Yer kalmayınca resim etkisiz konur ve bildirilir.
        let doc = parse(r#"<b><alphaModFix amt="30000"/></b>"#).unwrap();
        let e = Effects::read(doc.root_element(), &Palette::default(), None);
        let none = Budget::dull(1_000_000);
        assert_eq!(e.apply(&mut images, "p.jpg", &none), None);
        let mut warn = crate::warning::Warnings::default();
        none.report(&mut warn);
        assert_eq!(warn.into_vec(), [crate::Warning::Shape]);
    }

    #[test]
    fn pixels_follow_the_effects() {
        let mut png = Cursor::new(vec![]);
        image::RgbImage::from_fn(2, 1, |x, _| {
            image::Rgb(if x == 0 { [255; 3] } else { [200, 0, 0] })
        })
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
        let mut images = Images::new();
        images.insert("a.png".into(), Bytes::new(png.into_inner()));
        let mut run = |xml: &str| {
            let doc = parse(xml).unwrap();
            let blue = Rgba("0000FF".into(), 1.0);
            let e = Effects::read(doc.root_element(), &Palette::default(), Some(&blue));
            let name = e.apply(&mut images, "a.png", &Budget::default()).unwrap();
            let img = image::load_from_memory(&images[&name]).unwrap().to_rgba8();
            (img.get_pixel(0, 0).0, img.get_pixel(1, 0).0)
        };
        assert_eq!(
            run(r#"<b><alphaModFix amt="50000"/></b>"#).1,
            [200, 0, 0, 128]
        );
        let (white, red) = run(
            r#"<b><clrChange><clrFrom><srgbClr val="FFFFFF"/></clrFrom><clrTo><srgbClr val="FFFFFF"><alpha val="0"/></srgbClr></clrTo></clrChange></b>"#,
        );
        assert_eq!((white[3], red), (0, [200, 0, 0, 255]));
        // Fotoğraf griye dönünce de fotoğraf olarak yazılır; saydamlaşan PNG olur.
        let mut photo = Cursor::new(vec![]);
        image::RgbImage::from_pixel(16, 16, image::Rgb([200, 40, 40]))
            .write_to(&mut photo, ImageFormat::Jpeg)
            .unwrap();
        let photo = Bytes::new(photo.into_inner());
        for (xml, ext, alpha) in [
            ("<b><grayscl/></b>", "jpg", 255),
            (r#"<b><alphaModFix amt="50000"/></b>"#, "png", 128),
        ] {
            let mut own = Images::from([("p.jpg".to_owned(), photo.clone())]);
            let doc = parse(xml).unwrap();
            let e = Effects::read(doc.root_element(), &Palette::default(), None);
            let name = e.apply(&mut own, "p.jpg", &Budget::default()).unwrap();
            assert!(name.ends_with(ext), "{name}");
            let p = image::load_from_memory(&own[&name]).unwrap().to_rgba8();
            let p = p.get_pixel(8, 8).0;
            assert_eq!((p[3], p[0] == p[1]), (alpha, ext == "jpg"));
        }
        // Kırmızının (200, 0, 0) ışıklılığı 0,17'dir.
        let two = |t: u32| format!(r#"<b><biLevel thresh="{t}"/></b>"#);
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        assert_eq!(run(&two(50_000)), (white, black));
        assert_eq!(run(&two(10_000)), (white, white));
        let (_, g) = run("<b><grayscl/></b>");
        assert!(g[0] == g[1] && g[1] == g[2]);
        let (w, d) =
            run(r#"<b><duotone><prstClr val="black"/><schemeClr val="phClr"/></duotone></b>"#);
        assert_eq!(w, [0, 0, 255, 255]);
        assert!(d[2] < 60);
        // Çizimin rengi süzgeçle değişir; bildirimi olan dosyada da kök etiketin içine yazılır.
        let svg = "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 9 9\"><path d=\"M0 0h9v9z\"/></svg>";
        images.insert("b.svg".into(), Bytes::new(svg.as_bytes().to_vec()));
        let mut draw = |xml: &str| {
            let doc = parse(xml).unwrap();
            let e = Effects::read(doc.root_element(), &Palette::default(), None);
            let name = e.apply(&mut images, "b.svg", &Budget::default())?;
            Some(String::from_utf8(images[&name].to_vec()).unwrap())
        };
        let gray = draw(r#"<b><grayscl/><alphaModFix amt="50000"/></b>"#).unwrap();
        assert!(
            gray.contains("><g filter=\"url(#pf-renk)\" opacity=\"0.500\"><path"),
            "{gray}"
        );
        assert!(gray.contains("0.2126 0.7152 0.0722 0 0.0000"));
        let clear = draw(r#"<b><alphaModFix amt="50000"/></b>"#).unwrap();
        assert!(!clear.contains("filter") && clear.contains("<g opacity=\"0.500\"><path"));
        // Çizimde beyazın saydam yapılması, beyaz dolguları kaldırır.
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><path d="M0 0h9v9z" fill="#ffffff"/><path d="M0 0h9" stroke="#ffffff" fill="#123456"/></svg>"##;
        images.insert("c.svg".into(), Bytes::new(svg.as_bytes().to_vec()));
        let doc = parse(r#"<b><clrChange><clrFrom><srgbClr val="FFFFFF"/></clrFrom><clrTo><srgbClr val="FFFFFF"><alpha val="0"/></srgbClr></clrTo></clrChange></b>"#).unwrap();
        let e = Effects::read(doc.root_element(), &Palette::default(), None);
        let name = e.apply(&mut images, "c.svg", &Budget::default()).unwrap();
        let made = String::from_utf8(images[&name].to_vec()).unwrap();
        assert!(!made.contains("#ffffff") && made.contains(r##"stroke="none" fill="#123456""##));
        let none = parse(r#"<b><alphaModFix/></b>"#).unwrap();
        assert!(Effects::read(none.root_element(), &Palette::default(), None).is_empty());
    }
}
