//! Şekil ve resimlerin gölgesi, parıltısı ve yumuşak kenarı. PDF'te bulanıklık yoktur; şeklinki iç içe
//! geçen saydam katmanlarla solar, resminki resim olarak yazılır. Eğriler PowerPoint'in PDF'lerinden
//! ölçüldü: gölge şeklin kenarında yarı koyuluktadır, bulanıklık yarıçapının dörtte biri standart
//! sapmadır; parıltı yarıçapının yarısı dışarıda yarılanır, sapması altıda biridir; yumuşak kenar
//! yarıçapın 0,93'ü içeride yarılanır, sapması üçte biridir.

use std::fmt::Write;
use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, ImageFormat, ImageReader, Limits, Luma, RgbaImage};
use roxmltree::Node;
use typst::foundations::Bytes;

use super::color::{color, Fill, Rgba, Stroke};
use super::geometry::Geometry;
use super::mask::{cover, spread};
use super::paint::Painter;
use super::shape::{draw, geometry, reference, Frame, Look};
use super::{emu, percent};
use crate::typeset::{lit, pt, Images};
use crate::xml::{parse, real, NodeExt};

/// Katmanların şeklin kenarından uzaklığı, standart sapma cinsinden; dıştan içe.
const STEPS: [f64; 10] = [
    1.96, 1.28, 0.93, 0.67, 0.45, 0.25, 0.06, -0.25, -0.67, -1.44,
];

/// Kalabalık slaytta yeten kaba katmanlar ve başladığı şekil sayısı: binlerce gölgeli şekil yoksa
/// gigabaytlar tutar.
const COARSE: [f64; 3] = [0.97, 0.0, -0.97];
const CROWD: usize = 500;

/// PowerPoint etkili resimleri bu sıklıkta yazar: punto başına nokta (200 dpi).
const DENSE: f64 = 200.0 / 72.0;
/// Etkili resmin en çok noktası.
const MOST: f64 = 6_000_000.0;

#[derive(Clone, Debug, PartialEq)]
struct Shadow {
    blur: f64,
    /// Bulanmadan önce kenarın dışa kayması.
    swell: f64,
    dx: f64,
    dy: f64,
    /// Gölgenin boyu şeklin kaç katı.
    scale: (f64, f64),
    /// Büyüyen gölgenin yerinde kalan noktası (0–1).
    pin: (f64, f64),
    color: Rgba,
    /// Kaba katmanlarla çizilir.
    coarse: bool,
}

impl Painter<'_, '_> {
    /// Şeklin arkasına çizilecek gölge. `under`: yer tutucunun üst katmanlardaki karşılıkları.
    pub fn shadow(
        &mut self,
        n: Node,
        under: &[Node],
        props: Option<Node>,
        f: Frame,
        name: Option<&str>,
        look: &Look,
    ) -> String {
        if look.fill.paint().is_none() && look.line.is_none() {
            return String::new();
        }
        // Saydam şeklin gölgesi de o kadar siliktir.
        let solid = look
            .fill
            .paint()
            .or(look.line.as_ref().map(|l| l.paint.as_str()))
            .map_or(1.0, opacity);
        let mut out = String::new();
        for mut s in self.cast(n, under, f) {
            s.color.1 *= solid;
            if s.color.1 >= 0.02 {
                out += &layers(&s, props, f, name, look, &|a, b| s.paint(a, b));
            }
        }
        out
    }

    /// Resmin gölgesi. Saydam yerleri olan resminki resmin biçimindedir.
    pub fn picture_shadow(
        &mut self,
        n: Node,
        under: &[Node],
        props: Option<Node>,
        f: Frame,
        name: Option<&str>,
        filled: bool,
    ) -> String {
        let all = self.cast(n, under, f);
        if all.is_empty() {
            return String::new();
        }
        let full = Look {
            fill: Fill::Paint("black".into()),
            line: None,
            text: None,
        };
        let Some(blip) = n.kid("blipFill").and_then(|b| Some((b, self.blip(b)?))) else {
            return String::new();
        };
        let Some(data) = self.images.get(&blip.1).cloned() else {
            return String::new();
        };
        let whole = filled || super::effect::solid(&data);
        all.iter()
            .map(|s| {
                if whole {
                    layers(s, props, f, name, &full, &|a, b| s.paint(a, b))
                } else {
                    self.cutout(s, &data, blip.0, f).unwrap_or_default()
                }
            })
            .collect()
    }

    /// Yumuşak kenarın yarıçapı.
    pub fn soft_edge(&self, n: Node, under: &[Node]) -> Option<f64> {
        // Kabartılmış kenar erimez (PowerPoint'in kendi küçük resminden).
        let raised = n.kid("spPr").and_then(|p| p.kid("sp3d"));
        if raised.is_some_and(|r| r.kid("bevelT").is_some() || r.kid("bevelB").is_some()) {
            return None;
        }
        let read = |l: Node, _: Option<&Rgba>| emu(l.kid("softEdge")?.attr("rad"));
        self.effects(n, under, read)?.filter(|r| *r > 0.1)
    }

    /// Kenarı `soft` punto boyunca eriyen şekil. Çizgisi de erir; yalnız ondan ince erimede görünür.
    pub fn melt(
        props: Option<Node>,
        f: Frame,
        name: Option<&str>,
        look: &Look,
        soft: f64,
    ) -> String {
        let s = Shadow {
            blur: soft * 4.0 / 3.0,
            swell: -0.93 * soft,
            ..Shadow::default()
        };
        let paint = look.fill.paint().unwrap_or("none");
        let mut out = layers(&s, props, f, name, look, &|a, b| fade(paint, a, b));
        if look.line.as_ref().is_some_and(|l| l.width > soft) {
            let line = Look {
                fill: Fill::None,
                line: look.line.clone(),
                text: None,
            };
            out += &draw(&geometry(props, f).0, f, name, &line);
        }
        out
    }

    /// Kenarı eriyen resim: kırpılmış, şeklin boyunda, saydam bir resim.
    pub fn melted(
        &mut self,
        b: Node,
        g: &Geometry,
        f: Frame,
        soft: f64,
        alt: Option<&str>,
    ) -> Option<String> {
        if b.kid("tile").is_some()
            || moved(b.kid("stretch").and_then(|s| s.kid("fillRect")))
            || f.w < 1.0
            || f.h < 1.0
        {
            return None;
        }
        let name = self.blip(b)?;
        let cut = ["l", "t", "r", "b"].map(|k| {
            let v = b.kid("srcRect").and_then(|r| r.attr(k));
            v.and_then(percent).unwrap_or(0.0)
        });
        if cut.iter().any(|v| !(0.0..0.99).contains(v)) {
            return None;
        }
        let key = format!("{name} {soft} {cut:?} {f:?} {:?}", g.paths);
        let made = match self.names.get(&key) {
            Some(n) => n.clone()?,
            None => {
                let picture = open(self.images.get(&name)?)?;
                let of = |v: f64, n: u32| (v * f64::from(n)) as u32;
                let (w, h) = (picture.width(), picture.height());
                let part = picture.crop_imm(
                    of(cut[0], w),
                    of(cut[1], h),
                    of(1.0 - cut[0] - cut[2], w).max(1),
                    of(1.0 - cut[1] - cut[3], h).max(1),
                );
                let k = DENSE.min((MOST / (f.w * f.h)).sqrt());
                let px = |v: f64| ((v * k).round() as u32).max(1);
                let mut out = part
                    .resize_exact(px(f.w), px(f.h), FilterType::Triangle)
                    .to_rgba8();
                mirror(&mut out, f);
                // Örtü bulanık olduğundan kaba bir ızgara yeter.
                let k = k.min(18.0 / soft);
                let mask = spread(&cover(g, (f.w, f.h), k, 0), -0.93 * soft * k);
                let mask = image::imageops::blur(&mask, (soft / 3.0 * k).max(0.3) as f32);
                let mask =
                    image::imageops::resize(&mask, out.width(), out.height(), FilterType::Triangle);
                for (p, m) in out.pixels_mut().zip(mask.pixels()) {
                    p.0[3] = (u16::from(p.0[3]) * u16::from(m.0[0]) / 255) as u8;
                }
                let made = keep(self.images, &out);
                self.names.insert(key, made.clone());
                made?
            }
        };
        let alt = alt.map_or(String::new(), |a| format!(", alt: {}", lit(a)));
        Some(format!(
            "image(\"{made}\", width: {}, height: {}, fit: \"stretch\"{alt})",
            pt(f.w),
            pt(f.h)
        ))
    }

    /// Şeklin içine düşen gölge, dolgunun üstüne sürülecek boya olarak.
    pub fn inner_shadow(
        &mut self,
        n: Node,
        under: &[Node],
        g: &Geometry,
        f: Frame,
    ) -> Option<Fill> {
        const SIDE: f64 = 320.0;
        if f.w < 1.0 || f.h < 1.0 {
            return None;
        }
        let read = |l: Node, c: Option<&Rgba>| self.read(l.kid("innerShdw")?, c, f);
        let s = self.effects(n, under, read)??;
        let k = (SIDE / f.w.max(f.h)).min(4.0);
        let edge = (s.blur * k).ceil() as u32 + 1;
        let mut mask = cover(g, (f.w, f.h), k, edge);
        if s.blur * k > 1.0 {
            mask = image::imageops::blur(&mask, (s.blur / 4.0 * k) as f32);
        }
        // Gölge, kaydırılmış şeklin dışında kalan yerdir.
        let shade =
            RgbaImage::from_fn(mask.width() - 2 * edge, mask.height() - 2 * edge, |x, y| {
                let at = |v: u32, d: f64| (f64::from(v + edge) - d * k).round();
                let (x, y) = (at(x, s.dx), at(y, s.dy));
                let m = if x < 0.0 || y < 0.0 {
                    None
                } else {
                    mask.get_pixel_checked(x as u32, y as u32)
                };
                dot(&s.color, 1.0 - m.map_or(0.0, |m| f64::from(m.0[0]) / 255.0))
            });
        let name = keep(self.images, &shade)?;
        Some(Fill::Paint(format!(
            "tiling(size: ({}, {}), image(\"{name}\", width: {}, height: {}, fit: \"stretch\"))",
            pt(f.w + 2.0),
            pt(f.h + 2.0),
            pt(f.w),
            pt(f.h)
        )))
    }

    /// Resmin örtücü yerlerinin bulanık gölgesi, resim olarak.
    fn cutout(&mut self, s: &Shadow, data: &[u8], blip: Node, f: Frame) -> Option<String> {
        const SIDE: f64 = 320.0;
        // Kırpılmış ya da yayılmış resimde gölge atlanır.
        if moved(blip.kid("srcRect"))
            || moved(blip.kid("stretch").and_then(|s| s.kid("fillRect")))
            || f.w < 1.0
            || f.h < 1.0
        {
            return None;
        }
        let picture = open(data)?;
        // Punto başına nokta; dört yana bulanıklık kadar pay bırakılır.
        let k = (SIDE / f.w.max(f.h)).min(4.0);
        let pad = s.blur / 2.0 + s.swell + 1.0;
        let px = |v: f64| ((v * k).round() as u32).max(1);
        let mut small = picture
            .resize_exact(px(f.w), px(f.h), FilterType::Triangle)
            .to_rgba8();
        mirror(&mut small, f);
        let edge = px(pad);
        let mut mask = GrayImage::new(small.width() + 2 * edge, small.height() + 2 * edge);
        for (x, y, p) in small.enumerate_pixels() {
            mask.put_pixel(x + edge, y + edge, Luma([p.0[3]]));
        }
        mask = spread(&mask, s.swell * k);
        if s.blur * k > 1.0 {
            mask = image::imageops::blur(&mask, (s.blur / 4.0 * k) as f32);
        }
        let shade = RgbaImage::from_fn(mask.width(), mask.height(), |x, y| {
            dot(&s.color, f64::from(mask.get_pixel(x, y).0[0]) / 255.0)
        });
        let name = keep(self.images, &shade)?;
        let real = f64::from(edge) / k;
        Some(format!(
            "#place(top + left, dx: {}, dy: {}, image(\"{name}\", width: {}, height: {}, fit: \"stretch\"))",
            pt(s.dx - real),
            pt(s.dy - real),
            pt(f.w + 2.0 * real),
            pt(f.h + 2.0 * real)
        ))
    }

    /// Dış gölge ve parıltı; gölge alttadır.
    fn cast(&self, n: Node, under: &[Node], f: Frame) -> Vec<Shadow> {
        let read = |l: Node, c: Option<&Rgba>| {
            let glow = l.kid("glow").and_then(|g| {
                let far = emu(g.attr("rad"))?.clamp(0.0, 200.0);
                Some(Shadow {
                    blur: far * 4.0 / 6.0,
                    swell: far / 2.0,
                    color: color(g, self.kit.palette, c).filter(|c| c.1 >= 0.02 && far > 0.1)?,
                    ..Shadow::default()
                })
            });
            let shadow = l.kid("outerShdw").and_then(|s| self.read(s, c, f));
            shadow.into_iter().chain(glow).collect()
        };
        let mut all: Vec<Shadow> = self.effects(n, under, read).unwrap_or_default();
        let crowded = self.shapes > CROWD;
        all.iter_mut().for_each(|s| s.coarse = crowded);
        all
    }

    /// Şeklin kendi yazdığı, yer tutucudan gelen ya da temanın etki stilindeki etkileri okur. `read`in
    /// ikinci girdisi `phClr`in rengidir.
    fn effects<T>(
        &self,
        n: Node,
        under: &[Node],
        read: impl Fn(Node, Option<&Rgba>) -> T,
    ) -> Option<T> {
        // Dolgu gibi: her katmanda önce yazılı olan, sonra biçem.
        std::iter::once(n)
            .chain(under.iter().copied())
            .find_map(|n| {
                if let Some(e) = n.kid("spPr").and_then(|p| p.kid("effectLst")) {
                    return Some(Some(read(e, None)));
                }
                let (i, style) = reference(n, "effectRef")?;
                let p = self.kit.palette;
                let doc = p.art.effects.get(i - 1).and_then(|t| parse(t).ok());
                let list = doc
                    .as_ref()
                    .and_then(|d| d.root_element().find("effectLst"));
                Some(list.map(|l| read(l, color(style, p, None).as_ref())))
            })
            .flatten()
    }

    /// `outerShdw` ya da `innerShdw`.
    fn read(&self, s: Node, holder: Option<&Rgba>, f: Frame) -> Option<Shadow> {
        let length = |k: &str| emu(s.attr(k)).unwrap_or(0.0).clamp(0.0, 200.0);
        let turn = |k: &str| s.attr(k).and_then(real).unwrap_or(0.0) / 60_000.0;
        // Yere düşen, eğik gölge çizilmez.
        if turn("kx") != 0.0 || turn("ky") != 0.0 {
            return None;
        }
        let scale = |k: &str| s.attr(k).and_then(percent).unwrap_or(1.0);
        let (sx, sy) = (scale("sx"), scale("sy"));
        if !(0.2..=3.0).contains(&sx) || !(0.2..=3.0).contains(&sy) {
            return None;
        }
        let color = color(s, self.kit.palette, holder)?;
        if color.1 < 0.02 {
            return None;
        }
        // Şekille dönmeyen gölgenin yönü, şekil döndürülerek çizildiği için geri döndürülür.
        let fixed = matches!(s.attr("rotWithShape"), Some("0" | "false"));
        let angle = (turn("dir") - if fixed { f.turn } else { 0.0 }).to_radians();
        let far = length("dist");
        let side = s.attr("algn").unwrap_or("b");
        Some(Shadow {
            blur: length("blurRad"),
            swell: 0.0,
            dx: far * angle.cos(),
            dy: far * angle.sin(),
            scale: (sx, sy),
            pin: (
                match side {
                    "tl" | "l" | "bl" => 0.0,
                    "tr" | "r" | "br" => 1.0,
                    _ => 0.5,
                },
                match side {
                    "tl" | "t" | "tr" => 0.0,
                    "l" | "ctr" | "r" => 0.5,
                    _ => 1.0,
                },
            ),
            color,
            coarse: false,
        })
    }
}

impl Default for Shadow {
    fn default() -> Self {
        Shadow {
            blur: 0.0,
            swell: 0.0,
            dx: 0.0,
            dy: 0.0,
            scale: (1.0, 1.0),
            pin: (0.5, 0.5),
            color: Rgba("000000".into(), 1.0),
            coarse: false,
        }
    }
}

/// Şeklin iç içe katmanları. `paint`: altındaki katmanlar istenen koyuluğun ilk payına varmışken onu
/// ikinci paya çıkaran boya.
fn layers(
    s: &Shadow,
    props: Option<Node>,
    f: Frame,
    name: Option<&str>,
    look: &Look,
    paint: &dyn Fn(f64, f64) -> String,
) -> String {
    let mut out = String::new();
    let sigma = s.blur / 4.0;
    let steps: &[f64] = match s.coarse {
        _ if sigma < 0.1 => &[0.0],
        true => &COARSE,
        false => &STEPS,
    };
    let count = steps.len() as f64;
    for (i, z) in steps.iter().enumerate() {
        let paint = paint(i as f64 / count, (i + 1) as f64 / count);
        let grow = s.swell + z * sigma;
        let (w, h) = (
            (f.w * s.scale.0 + 2.0 * grow).max(0.0),
            (f.h * s.scale.1 + 2.0 * grow).max(0.0),
        );
        let mine = Frame { w, h, ..f };
        let (x, y) = (
            s.dx + f.w * (1.0 - s.scale.0) * s.pin.0 - grow,
            s.dy + f.h * (1.0 - s.scale.1) * s.pin.1 - grow,
        );
        let line = look.line.as_ref().map(|l| Stroke {
            code: format!("(paint: {paint}, thickness: {})", pt(l.width + 2.0 * grow)),
            paint: paint.clone(),
            width: (l.width + 2.0 * grow).max(0.1),
            ends: l.ends,
        });
        let code = if look.fill.paint().is_none() {
            // Yalnız çizgi: çizgi kalınlaşır, şekil büyümez.
            let Some(l) = line.filter(|_| {
                look.line
                    .as_ref()
                    .is_some_and(|l| l.width + 2.0 * grow > 0.05)
            }) else {
                continue;
            };
            let (g, _) = geometry(props, f);
            let code = draw(
                &g,
                f,
                name,
                &Look {
                    fill: Fill::None,
                    line: Some(l),
                    text: None,
                },
            );
            let _ = write!(
                out,
                "#place(top + left, dx: {}, dy: {}, block(width: {}, height: {})[{code}])",
                pt(s.dx),
                pt(s.dy),
                pt(f.w),
                pt(f.h)
            );
            continue;
        } else if w < 0.1 || h < 0.1 {
            continue;
        } else if name == Some("rect") {
            // Bulanık köşe yuvarlaktır.
            format!(
                "#place(top + left, rect(width: {}, height: {}, radius: {}, fill: {paint}, stroke: none))",
                pt(w),
                pt(h),
                pt((1.5 * sigma + z * sigma + s.swell.max(0.0)).clamp(0.0, w.min(h) / 2.0))
            )
        } else {
            let (g, _) = geometry(props, mine);
            draw(
                &g,
                mine,
                name,
                &Look {
                    fill: Fill::Paint(paint),
                    line: None,
                    text: None,
                },
            )
        };
        let _ = write!(
            out,
            "#place(top + left, dx: {}, dy: {}, block(width: {}, height: {})[{code}])",
            pt(x),
            pt(y),
            pt(w),
            pt(h)
        );
    }
    out
}

impl Shadow {
    /// Üst üste binen katmanlar birlikte istenen koyuluğa varır.
    fn paint(&self, done: f64, next: f64) -> String {
        Rgba(self.color.0.clone(), layer(self.color.1, done, next)).code()
    }
}

/// `full` örtücülüğün `done` payı altta dururken onu `next` paya çıkaran katmanın örtücülüğü.
fn layer(full: f64, done: f64, next: f64) -> f64 {
    (1.0 - (1.0 - full * next) / (1.0 - full * done).max(1e-6)).max(0.002)
}

/// Boyanın her rengini [`layer`]daki kadar saydam yapar.
fn fade(paint: &str, done: f64, next: f64) -> String {
    let mut parts = paint.split("rgb(\"#");
    let mut out = parts.next().unwrap_or("").to_owned();
    for p in parts {
        let (hex, rest) = p.split_once("\")").unwrap_or((p, ""));
        let clear = rest
            .strip_prefix(".transparentize(")
            .and_then(|t| t.split_once("%)"));
        let (own, rest) = clear.map_or((1.0, rest), |(v, rest)| {
            (1.0 - v.parse::<f64>().unwrap_or(0.0) / 100.0, rest)
        });
        out += &Rgba(hex.to_owned(), layer(own, done, next)).code();
        out += rest;
    }
    out
}

/// Kırpan ya da yayan dikdörtgen gerçekten bir şey değiştiriyor mu.
fn moved(n: Option<Node>) -> bool {
    n.is_some_and(|n| n.attributes().any(|a| !matches!(a.value(), "0" | "")))
}

fn open(data: &[u8]) -> Option<DynamicImage> {
    let mut r = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    r.limits(Limits::default());
    r.decode().ok()
}

fn mirror(picture: &mut RgbaImage, f: Frame) {
    if f.flip.0 {
        image::imageops::flip_horizontal_in_place(picture);
    }
    if f.flip.1 {
        image::imageops::flip_vertical_in_place(picture);
    }
}

/// Rengin `share` kadar örten noktası.
fn dot(c: &Rgba, share: f64) -> image::Rgba<u8> {
    let hex = u32::from_str_radix(&c.0, 16).unwrap_or(0);
    let [_, red, green, blue] = hex.to_be_bytes();
    image::Rgba([red, green, blue, (share * c.1 * 255.0).round() as u8])
}

/// Yeni resmi belleğe koyar; adını döndürür.
fn keep(images: &mut Images, picture: &RgbaImage) -> Option<String> {
    let mut png = Cursor::new(vec![]);
    picture.write_to(&mut png, ImageFormat::Png).ok()?;
    let name = format!("i{}.png", images.len());
    images.insert(name.clone(), Bytes::new(png.into_inner()));
    Some(name)
}

/// Boyanın örtücülüğü; geçişte renklerin ortalaması.
fn opacity(paint: &str) -> f64 {
    let all: Vec<f64> = paint
        .split("rgb(")
        .skip(1)
        .map(|c| {
            let after = c.split_once(')').map_or("", |c| c.1);
            after
                .strip_prefix(".transparentize(")
                .and_then(|t| t.split_once('%')?.0.parse::<f64>().ok())
                .map_or(1.0, |t| 1.0 - t / 100.0)
        })
        .collect();
    if all.is_empty() {
        1.0
    } else {
        all.iter().sum::<f64>() / all.len() as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opacity_is_read_from_the_paint() {
        let clear = Rgba("FF0000".into(), 0.25).code();
        assert!((opacity(&clear) - 0.25).abs() < 1e-9);
        assert_eq!(opacity(&Rgba("FF0000".into(), 1.0).code()), 1.0);
        let mixed = format!("gradient.linear(({clear}, 0%), (rgb(\"#00FF00\"), 100%))");
        assert!((opacity(&mixed) - 0.625).abs() < 1e-9);
        assert_eq!(opacity("white"), 1.0);
    }

    /// Katmanlar üst üste gelince istenen koyuluğa varır, dışa doğru solar.
    #[test]
    fn layers_add_up_to_the_wanted_darkness() {
        for steps in [&STEPS[..], &COARSE] {
            assert!(steps.is_sorted_by(|a, b| a > b));
            let n = steps.len() as f64;
            let mut left = 1.0;
            for i in 0..steps.len() {
                left *= 1.0 - layer(0.65, i as f64 / n, (i + 1) as f64 / n);
                // Şimdiye kadarki katmanlar koyuluğun kendilerine düşen payını verir.
                let want = 0.65 * (i + 1) as f64 / n;
                assert!((1.0 - left - want).abs() < 1e-9, "{i} {left}");
            }
        }
    }
}
