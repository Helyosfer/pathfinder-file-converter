//! EMF ve WMF (Windows çizim kayıtları) → SVG. Office logo, simge ve eski çizimleri böyle saklar.
//! Yalnız çizim kayıtları okunur; dosya dışına başvuru yoktur.

use std::fmt::Write;
use std::io::Cursor;

use super::budget::Budget;
use super::codepage::decode;
use super::symbols::{is_symbol_font, letter};

/// Bundan çok kayıt okunmaz.
const MAX_RECORDS: usize = 200_000;
/// Bir kayıttan alınan en çok nokta; bundan çoğunun yazılışı zaten çizimin sınırını aşar.
pub(super) const MAX_DOTS: usize = 6_000_000;

#[derive(Clone, Debug)]
enum Object {
    Pen {
        color: Option<String>,
        width: f64,
        dash: bool,
    },
    Brush(Option<String>),
    Font {
        height: f64,
        bold: bool,
        italic: bool,
        family: String,
        turn: f64,
        /// Tek baytlık yazının harf takımı.
        charset: u8,
    },
    Other,
}

#[derive(Clone, Debug)]
struct State {
    pen: (Option<String>, f64, bool),
    brush: Option<String>,
    font: (f64, bool, bool, String, f64),
    charset: u8,
    text: String,
    /// Zemin rengi: `ETO_OPAQUE` yazının kutusunu bununla doldurur.
    back: String,
    align: u32,
    even_odd: bool,
    at: (f64, f64),
    win: [f64; 4],
    view: [f64; 4],
    mode: u32,
    world: [f64; 6],
    /// Yaylar saat yönünde.
    clockwise: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Arc {
    Open,
    Chord,
    Pie,
}

struct Pad<'b> {
    budget: &'b Budget,
    s: State,
    saved: Vec<State>,
    objects: Vec<Option<Object>>,
    out: String,
    path: Option<String>,
    /// Simgenin maskesi (AND); ardından gelen resmin saydamlığı olur.
    mask: Option<([f64; 4], image::DynamicImage)>,
    /// Çizilenlerin sınırı.
    seen: [f64; 4],
}

pub(super) struct Bytes<'a>(pub &'a [u8]);

impl Bytes<'_> {
    pub fn u16(&self, i: usize) -> u32 {
        self.0
            .get(i..i + 2)
            .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])))
    }
    pub fn i16(&self, i: usize) -> f64 {
        self.0
            .get(i..i + 2)
            .map_or(0.0, |b| f64::from(i16::from_le_bytes([b[0], b[1]])))
    }
    pub fn u32(&self, i: usize) -> u32 {
        self.0
            .get(i..i + 4)
            .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn i32(&self, i: usize) -> f64 {
        f64::from(self.u32(i) as i32)
    }
    pub fn f32(&self, i: usize) -> f64 {
        let v = f64::from(f32::from_bits(self.u32(i)));
        if v.is_finite() {
            v.clamp(-1e7, 1e7)
        } else {
            0.0
        }
    }
    pub fn color(&self, i: usize) -> String {
        let b = self.0.get(i..i + 3).unwrap_or(&[0, 0, 0]);
        format!("#{:02x}{:02x}{:02x}", b[0], b[1], b[2])
    }
}

/// Çizim SVG'si; tanınmayan ya da boş dosyada `None`.
pub(crate) fn to_svg(data: &[u8], budget: &Budget) -> Option<String> {
    nested(data, 0, budget).filter(|svg| budget.drawing(svg.len()))
}

/// Çizimin PDF olarak saklanan aslı: dosyanın kendisi ya da EMF'nin içindeki kopyası. Office'in Mac
/// sürümü çizimi böyle yazar; EMF'nin kendi kayıtları renksiz ve kabadır.
pub(crate) fn inner_pdf(data: &[u8]) -> Option<&[u8]> {
    if data.starts_with(b"%PDF-") {
        return Some(data);
    }
    let b = Bytes(data);
    if b.u32(0) != 1 || data.get(40..44) != Some(b" EMF") {
        return None;
    }
    let mut i = 0usize;
    for _ in 0..64 {
        // "Birden çok biçim" yorumu: her biçimin imzası, sürümü, boyu ve yeri.
        if b.u32(i) == 70
            && data.get(i + 12..i + 16) == Some(b"GDIC")
            && b.u32(i + 16) == 0x4000_0004
        {
            for at in (0..b.u32(i + 36).min(8) as usize).map(|k| i + 40 + k * 16) {
                if b.u32(at) == 0x5044_4620 {
                    let from = (i + 12).checked_add(b.u32(at + 12) as usize)?;
                    let to = from.checked_add(b.u32(at + 8) as usize)?;
                    return data.get(from..to).filter(|d| d.starts_with(b"%PDF-"));
                }
            }
        }
        let size = b.u32(i + 4) as usize;
        if size < 8 {
            return None;
        }
        i = i.checked_add(size).filter(|i| *i < data.len())?;
    }
    None
}

/// `depth`: kaçıncı iç içe çizim.
pub(super) fn nested(data: &[u8], depth: usize, budget: &Budget) -> Option<String> {
    let b = Bytes(data);
    if b.u32(0) == 1 && data.get(40..44) == Some(b" EMF") {
        emf(data, depth, budget)
    } else if data.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A])
        || matches!(b.u16(0), 1 | 2) && b.u16(2) == 9
    {
        wmf(data, budget)
    } else {
        None
    }
}

impl<'b> Pad<'b> {
    fn new(budget: &'b Budget) -> Self {
        Pad {
            budget,
            s: State {
                pen: (Some("#000000".into()), 0.0, false),
                brush: Some("#ffffff".into()),
                font: (12.0, false, false, "Liberation Sans".into(), 0.0),
                charset: 0,
                text: "#000000".into(),
                back: "#ffffff".into(),
                align: 0,
                even_odd: true,
                at: (0.0, 0.0),
                win: [0.0, 0.0, 1.0, 1.0],
                view: [0.0, 0.0, 1.0, 1.0],
                mode: 1,
                world: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                clockwise: false,
            },
            saved: vec![],
            objects: vec![],
            out: String::new(),
            path: None,
            mask: None,
            seen: [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        }
    }

    fn scale(&self) -> (f64, f64) {
        if self.s.mode < 7 {
            return (1.0, 1.0);
        }
        let k = |v: f64, w: f64| if w == 0.0 { 1.0 } else { v / w };
        (
            k(self.s.view[2], self.s.win[2]),
            k(self.s.view[3], self.s.win[3]),
        )
    }

    fn map(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let w = &self.s.world;
        let (x, y) = (x * w[0] + y * w[2] + w[4], x * w[1] + y * w[3] + w[5]);
        let (kx, ky) = self.scale();
        (
            (x - self.s.win[0]) * kx + self.s.view[0],
            (y - self.s.win[1]) * ky + self.s.view[1],
        )
    }

    fn see(&mut self, p: (f64, f64)) {
        let m = 1e7;
        let (x, y) = (p.0.clamp(-m, m), p.1.clamp(-m, m));
        self.seen = [
            self.seen[0].min(x),
            self.seen[1].min(y),
            self.seen[2].max(x),
            self.seen[3].max(y),
        ];
    }

    fn unit(&self) -> f64 {
        let (kx, ky) = self.scale();
        let w = &self.s.world;
        ((kx * ky).abs() * (w[0] * w[3] - w[1] * w[2]).abs()).sqrt()
    }

    fn create(&mut self, i: Option<usize>, o: Object) {
        match i {
            Some(i) if i < 65_536 => {
                if self.objects.len() <= i {
                    self.objects.resize(i + 1, None);
                }
                self.objects[i] = Some(o);
            }
            Some(_) => {}
            // WMF: ilk boş yere.
            None => match self.objects.iter().position(Option::is_none) {
                Some(i) => self.objects[i] = Some(o),
                None if self.objects.len() < 65_536 => self.objects.push(Some(o)),
                None => {}
            },
        }
    }

    fn select(&mut self, i: u32) {
        let o = if i & 0x8000_0000 != 0 {
            match i & 0xFF {
                0 => Object::Brush(Some("#ffffff".into())),
                1 => Object::Brush(Some("#c0c0c0".into())),
                2 => Object::Brush(Some("#808080".into())),
                3 => Object::Brush(Some("#404040".into())),
                4 => Object::Brush(Some("#000000".into())),
                5 => Object::Brush(None),
                6 => Object::Pen {
                    color: Some("#ffffff".into()),
                    width: 0.0,
                    dash: false,
                },
                7 => Object::Pen {
                    color: Some("#000000".into()),
                    width: 0.0,
                    dash: false,
                },
                8 => Object::Pen {
                    color: None,
                    width: 0.0,
                    dash: false,
                },
                _ => return,
            }
        } else {
            match self.objects.get(i as usize) {
                Some(Some(o)) => o.clone(),
                _ => return,
            }
        };
        match o {
            Object::Pen { color, width, dash } => self.s.pen = (color, width, dash),
            Object::Brush(c) => self.s.brush = c,
            Object::Font {
                height,
                bold,
                italic,
                family,
                turn,
                charset,
            } => {
                self.s.font = (height, bold, italic, family, turn);
                self.s.charset = charset;
            }
            Object::Other => {}
        }
    }

    fn style(&self, fill: bool, line: bool) -> String {
        let mut s = match (&self.s.brush, fill) {
            (Some(c), true) => format!(" fill=\"{c}\""),
            _ => " fill=\"none\"".into(),
        };
        if fill && self.s.even_odd {
            s += " fill-rule=\"evenodd\"";
        }
        if let (Some(c), true) = (&self.s.pen.0, line) {
            let w = (self.s.pen.1 * self.unit()).max(0.7);
            let _ = write!(s, " stroke=\"{c}\" stroke-width=\"{w:.2}\"");
            if self.s.pen.2 {
                let _ = write!(s, " stroke-dasharray=\"{:.1}\"", w * 3.0);
            }
        }
        s
    }

    fn shape(&mut self, d: &str, fill: bool, line: bool) {
        if d.is_empty() {
            return;
        }
        if let Some(p) = &mut self.path {
            if !self.budget.full(p.len()) {
                p.push_str(d);
            }
            return;
        }
        let st = self.style(fill, line);
        let _ = write!(self.out, "<path d=\"{d}\"{st}/>");
    }

    /// Birden çok parça tek yolda. `sizes`: parçaların nokta sayıları; `dots`: sayı ve yerden noktalar;
    /// `from`: ilk noktanın yeri, `step`: bir noktanın baytı.
    fn polys(
        &mut self,
        sizes: impl Iterator<Item = usize>,
        dots: impl Fn(usize, usize) -> Vec<(f64, f64)>,
        from: usize,
        step: usize,
        close: bool,
    ) -> String {
        let (mut at, mut d) = (from, String::new());
        for n in sizes {
            let v = dots(n, at);
            // Kayıt bitti: sayıların gerisi uydurmadır.
            if v.is_empty() && n > 0 || self.budget.full(d.len()) {
                break;
            }
            at += v.len() * step;
            d += &self.poly(&v, close);
        }
        d
    }

    fn poly(&mut self, pts: &[(f64, f64)], close: bool) -> String {
        let mut d = String::new();
        for (i, p) in pts.iter().enumerate() {
            if self.budget.full(d.len()) {
                break;
            }
            let p = self.map(*p);
            self.see(p);
            let _ = write!(d, "{}{:.2} {:.2}", if i == 0 { "M" } else { "L" }, p.0, p.1);
        }
        if close && !d.is_empty() {
            d.push('Z');
        }
        d
    }

    /// `start`: ilk nokta şimdiki konumdur.
    fn bezier(&mut self, pts: &[(f64, f64)], start: bool) -> String {
        let mut all = vec![];
        if start {
            all.push(self.s.at);
        }
        all.extend_from_slice(pts);
        if all.len() < 4 {
            return String::new();
        }
        let p: Vec<_> = all.iter().map(|p| self.map(*p)).collect();
        p.iter().for_each(|p| self.see(*p));
        let mut d = format!("M{:.2} {:.2}", p[0].0, p[0].1);
        for c in p[1..].as_chunks::<3>().0 {
            if self.budget.full(d.len()) {
                break;
            }
            let _ = write!(
                d,
                "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                c[0].0, c[0].1, c[1].0, c[1].1, c[2].0, c[2].1
            );
        }
        d
    }

    fn ellipse(&mut self, [l, t, r, b]: [f64; 4]) {
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        let pts: Vec<_> = (0..72)
            .map(|i| {
                let a = f64::from(i) * std::f64::consts::PI / 36.0;
                (cx + rx * a.cos(), cy + ry * a.sin())
            })
            .collect();
        let d = self.poly(&pts, true);
        self.shape(&d, true, true);
    }

    /// Kutuya sığan elipsin, `from` ile `to` doğrultuları arasında saat yönünün tersine giden yayı.
    fn bow(&self, [l, t, r, b]: [f64; 4], from: (f64, f64), to: (f64, f64)) -> Vec<(f64, f64)> {
        use std::f64::consts::{PI, TAU};
        let (cx, cy, rx, ry) = ((l + r) / 2.0, (t + b) / 2.0, (r - l) / 2.0, (b - t) / 2.0);
        if rx == 0.0 || ry == 0.0 {
            return vec![];
        }
        let angle = |p: (f64, f64)| ((p.1 - cy) / ry).atan2((p.0 - cx) / rx);
        let (a, b) = (angle(from), angle(to));
        // y aşağı büyür: saat yönünde açı artar.
        let span = if self.s.clockwise {
            (b - a).rem_euclid(TAU)
        } else {
            -(a - b).rem_euclid(TAU)
        };
        let span = if span == 0.0 { TAU } else { span };
        let n = (span.abs() / (PI / 36.0)).ceil().max(1.0) as usize;
        (0..=n)
            .map(|i| a + span * i as f64 / n as f64)
            .map(|a| (cx + rx * a.cos(), cy + ry * a.sin()))
            .collect()
    }

    /// Yay, kiriş (iki ucu birleşik) ya da dilim (iki ucu ortaya bağlı).
    fn arc(&mut self, area: [f64; 4], from: (f64, f64), to: (f64, f64), kind: Arc) {
        let mut pts = self.bow(area, from, to);
        if kind == Arc::Pie && !pts.is_empty() {
            pts.push(((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0));
        }
        let closed = kind != Arc::Open;
        let d = self.poly(&pts, closed);
        self.shape(&d, closed, true);
    }

    fn line_to(&mut self, to: (f64, f64)) {
        let from = self.s.at;
        self.s.at = to;
        if let Some(p) = &self.path {
            let begin = p.is_empty() || p.ends_with('Z');
            let d = self.poly(&[from, to], false);
            let d = if begin {
                d
            } else {
                d[d.rfind('L').unwrap_or(0)..].to_owned()
            };
            self.shape(&d, false, true);
            return;
        }
        let d = self.poly(&[from, to], false);
        self.shape(&d, false, true);
    }

    /// Tek baytlık yazı. Simge yazı tipinin baytları harf değil numaradır.
    fn spell(&self, bytes: Option<&[u8]>) -> String {
        let bytes = bytes.unwrap_or(&[]);
        if is_symbol_font(&self.s.font.3) {
            return bytes.iter().map(|b| char::from(*b)).collect();
        }
        decode(bytes, self.s.charset)
    }

    fn write(&mut self, x: f64, y: f64, text: &str) {
        let text = text.trim_end_matches('\0');
        // Eski formüllerin işaretleri simge yazı tipindendir (Σ, √, π).
        let signs: String;
        let symbol = is_symbol_font(&self.s.font.3);
        let text = if symbol {
            signs = text.chars().map(|c| letter(&self.s.font.3, c)).collect();
            &signs
        } else {
            text
        };
        if text.trim().is_empty() || !self.budget.text(text.chars().count()) {
            return;
        }
        let (h, bold, italic, family, turn) = self.s.font.clone();
        let at = if self.s.align & 1 != 0 {
            self.s.at
        } else {
            (x, y)
        };
        let (px, py) = self.map(at);
        let size = (h.abs() * self.unit()).clamp(0.5, 5000.0);
        // Olumlu yükseklik satır yüksekliğidir, olumsuz olan harf boyu.
        let size = if h > 0.0 { size * 0.87 } else { size };
        let py = match self.s.align & 0x18 {
            0x18 => py,
            0x08 => py - size * 0.21,
            _ => py + size * 0.91,
        };
        let anchor = match self.s.align & 6 {
            6 => "middle",
            2 => "end",
            _ => "start",
        };
        self.see((px, py - size));
        self.see((
            px + if anchor == "start" {
                size * 0.5 * text.chars().count() as f64
            } else {
                0.0
            },
            py,
        ));
        let safe = escape(text);
        let family = if symbol {
            "DejaVu Sans".into()
        } else {
            clean_family(&family)
        };
        let _ = write!(
            self.out,
            "<text x=\"{px:.2}\" y=\"{py:.2}\" font-family=\"{family}, Liberation Sans, DejaVu Sans\" font-size=\"{size:.2}\" text-anchor=\"{anchor}\" fill=\"{}\"{}{}{}>{safe}</text>",
            self.s.text,
            if bold { " font-weight=\"bold\"" } else { "" },
            if italic { " font-style=\"italic\"" } else { "" },
            if turn != 0.0 { format!(" transform=\"rotate({:.1} {px:.2} {py:.2})\"", -turn) } else { String::new() }
        );
    }

    /// Yazının arkasındaki düz kutu; `options`: yazı kaydının ayarları.
    fn behind(&mut self, options: u32, [l, t, r, b]: [f64; 4]) {
        const OPAQUE: u32 = 2;
        if options & OPAQUE == 0 || l == r || t == b {
            return;
        }
        let d = self.poly(&[(l, t), (r, t), (r, b), (l, b)], true);
        let _ = write!(self.out, "<path d=\"{d}\" fill=\"{}\"/>", self.s.back);
    }

    fn picture(&mut self, [x, y, w, h]: [f64; 4], png: &[u8]) {
        let (a, b) = (self.map((x, y)), self.map((x + w, y + h)));
        self.see(a);
        self.see(b);
        let (w, h) = ((b.0 - a.0).abs(), (b.1 - a.1).abs());
        if w < 0.01 || h < 0.01 {
            return;
        }
        let _ = write!(
            self.out,
            "<image x=\"{:.2}\" y=\"{:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" preserveAspectRatio=\"none\" href=\"data:image/png;base64,{}\"/>",
            a.0.min(b.0), a.1.min(b.1), base64(png)
        );
    }

    fn stamp(&mut self, dest: [f64; 4], img: image::DynamicImage, rop: u32) {
        const AND: u32 = 0x0088_00C6;
        if rop == AND {
            self.mask = Some((dest, img));
            return;
        }
        let mut img = img;
        if let Some((at, m)) = self.mask.take() {
            if at == dest && (m.width(), m.height()) == (img.width(), img.height()) {
                let m = m.to_luma8();
                let mut c = img.to_rgba8();
                for (p, k) in c.pixels_mut().zip(m.pixels()) {
                    // Maskede beyaz olan yer zemini gösterir.
                    p.0[3] = 255 - k.0[0];
                }
                img = image::DynamicImage::ImageRgba8(c);
            }
        }
        let mut out = Cursor::new(vec![]);
        if img.write_to(&mut out, image::ImageFormat::Png).is_ok() {
            self.picture(dest, out.get_ref());
        }
    }

    /// Desen ya da düz renk doldurma (kaynaksız BitBlt).
    fn paint(&mut self, [x, y, w, h]: [f64; 4], rop: u32) {
        let color = match rop {
            0x00F0_0021 => self.s.brush.clone(),
            0x0000_0042 => Some("#000000".into()),
            0x00FF_0062 => Some("#ffffff".into()),
            _ => None,
        };
        if let Some(c) = color {
            let d = self.poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true);
            let _ = write!(self.out, "<path d=\"{d}\" fill=\"{c}\"/>");
        }
    }

    fn finish(self, frame: Option<[f64; 4]>) -> Option<String> {
        let [l, t, r, b] = frame.unwrap_or(self.seen);
        let (w, h) = (r - l, b - t);
        if self.out.is_empty() || !(w > 0.0 && h > 0.0 && w < 1e8 && h < 1e8) {
            return None;
        }
        Some(format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{l:.2} {t:.2} {w:.2} {h:.2}\" width=\"{w:.2}\" height=\"{h:.2}\" preserveAspectRatio=\"none\">{}</svg>",
            self.out
        ))
    }
}

/// SVG'ye güvenle yazılabilen metin.
pub(super) fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '&' => "&amp;".into(),
            c => c.to_string(),
        })
        .collect()
}

pub(super) fn clean_family(family: &str) -> String {
    let family: String = family
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect();
    if family.to_lowercase().contains("times") {
        "Liberation Serif".into()
    } else if family.is_empty() {
        "Liberation Sans".into()
    } else {
        family
    }
}

/// `size` baytlık kaydın `at`ten sonrasına sığan, her biri `step` baytlık noktaların sayısı.
fn room(size: usize, at: usize, step: usize) -> usize {
    (size.saturating_sub(at) / step).min(MAX_DOTS)
}

fn emf(data: &[u8], depth: usize, budget: &Budget) -> Option<String> {
    let mut p = Pad::new(budget);
    let head = Bytes(data);
    let bounds = [8, 12, 16, 20].map(|i| head.i32(i));
    // Çerçeve 0,01 mm; aygıt birimine çevrilir.
    let frame = [24, 28, 32, 36].map(|i| head.i32(i));
    let (dx, dy) = (head.i32(72), head.i32(76));
    let (mx, my) = (head.i32(80), head.i32(84));
    let mut i = 0;
    for n in 0..=MAX_RECORDS {
        let kind = head.u32(i);
        let size = head.u32(i + 4) as usize;
        if size < 8 || budget.full(p.out.len()) {
            break;
        }
        if n == MAX_RECORDS {
            budget.cut();
            break;
        }
        let Some(rec) = data.get(i..i + size) else {
            break;
        };
        i += size;
        let r = Bytes(rec);
        let pts32 = |n: usize, at: usize| -> Vec<(f64, f64)> {
            (0..n.min(room(size, at, 8)))
                .map(|k| (r.i32(at + k * 8), r.i32(at + k * 8 + 4)))
                .collect()
        };
        let pts16 = |n: usize, at: usize| -> Vec<(f64, f64)> {
            (0..n.min(room(size, at, 4)))
                .map(|k| (r.i16(at + k * 4), r.i16(at + k * 4 + 2)))
                .collect()
        };
        let n = r.u32(24) as usize;
        match kind {
            14 => break,
            9 => p.s.win = [p.s.win[0], p.s.win[1], r.i32(8), r.i32(12)],
            10 => (p.s.win[0], p.s.win[1]) = (r.i32(8), r.i32(12)),
            11 => p.s.view = [p.s.view[0], p.s.view[1], r.i32(8), r.i32(12)],
            12 => (p.s.view[0], p.s.view[1]) = (r.i32(8), r.i32(12)),
            17 => p.s.mode = r.u32(8),
            19 => p.s.even_odd = r.u32(8) != 2,
            22 => p.s.align = r.u32(8),
            24 => p.s.text = r.color(8),
            25 => p.s.back = r.color(8),
            27 => {
                p.s.at = (r.i32(8), r.i32(12));
                let at = p.s.at;
                if p.path.is_some() {
                    let d = p.poly(&[at], false);
                    p.shape(&d, false, false);
                }
            }
            33 if p.saved.len() < 1000 => p.saved.push(p.s.clone()),
            34 => {
                let back = (-r.i32(8)).clamp(1.0, 1000.0) as usize;
                for _ in 0..back {
                    if let Some(s) = p.saved.pop() {
                        p.s = s;
                    }
                }
            }
            35 => p.s.world = [8, 12, 16, 20, 24, 28].map(|i| r.f32(i)),
            36 => {
                let m = [8, 12, 16, 20, 24, 28].map(|i| r.f32(i));
                let mul = |a: [f64; 6], b: [f64; 6]| {
                    [
                        a[0] * b[0] + a[1] * b[2],
                        a[0] * b[1] + a[1] * b[3],
                        a[2] * b[0] + a[3] * b[2],
                        a[2] * b[1] + a[3] * b[3],
                        a[4] * b[0] + a[5] * b[2] + b[4],
                        a[4] * b[1] + a[5] * b[3] + b[5],
                    ]
                    .map(|v| v.clamp(-1e9, 1e9))
                };
                match r.u32(32) {
                    1 => p.s.world = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                    2 => p.s.world = mul(m, p.s.world),
                    3 => p.s.world = mul(p.s.world, m),
                    4 => p.s.world = m,
                    _ => {}
                }
            }
            37 => p.select(r.u32(8)),
            38 => {
                let style = r.u32(12);
                let pen = Object::Pen {
                    color: (style & 0xF != 5).then(|| r.color(24)),
                    width: r.i32(16).abs(),
                    dash: (1..=4).contains(&(style & 0xF)),
                };
                p.create(Some(r.u32(8) as usize), pen);
            }
            39 => p.create(
                Some(r.u32(8) as usize),
                Object::Brush((r.u32(12) != 1).then(|| r.color(16))),
            ),
            40 => {
                if let Some(o) = p.objects.get_mut(r.u32(8) as usize) {
                    *o = None;
                }
            }
            95 => {
                let style = r.u32(28);
                let pen = Object::Pen {
                    color: (style & 0xF != 5).then(|| r.color(40)),
                    width: f64::from(r.u32(32).min(100_000)),
                    dash: (1..=4).contains(&(style & 0xF)),
                };
                p.create(Some(r.u32(8) as usize), pen);
            }
            93 | 94 => p.create(Some(r.u32(8) as usize), Object::Other),
            82 => {
                let name: Vec<u16> = (0..32)
                    .map(|k| r.u16(40 + k * 2) as u16)
                    .take_while(|c| *c != 0)
                    .collect();
                let font = Object::Font {
                    height: r.i32(12),
                    turn: r.i32(20) / 10.0,
                    bold: r.u32(28) >= 600,
                    italic: rec.get(32).is_some_and(|b| *b != 0),
                    charset: rec.get(35).copied().unwrap_or(0),
                    family: String::from_utf16_lossy(&name),
                };
                p.create(Some(r.u32(8) as usize), font);
            }
            54 => p.line_to((r.i32(8), r.i32(12))),
            42 => p.ellipse([8, 12, 16, 20].map(|i| r.i32(i))),
            45..=47 | 55 => {
                let area = [8, 12, 16, 20].map(|i| r.i32(i));
                let (from, to) = ((r.i32(24), r.i32(28)), (r.i32(32), r.i32(36)));
                match kind {
                    45 => p.arc(area, from, to, Arc::Open),
                    46 => p.arc(area, from, to, Arc::Chord),
                    47 => p.arc(area, from, to, Arc::Pie),
                    _ => p.bow(area, from, to).into_iter().for_each(|q| p.line_to(q)),
                }
            }
            57 => p.s.clockwise = r.u32(8) == 2,
            43 | 44 => {
                let [l, t, x, b] = [8, 12, 16, 20].map(|i| r.i32(i));
                let d = p.poly(&[(l, t), (x, t), (x, b), (l, b)], true);
                p.shape(&d, true, true);
            }
            2 | 85 => {
                let v = if kind == 2 {
                    pts32(n, 28)
                } else {
                    pts16(n, 28)
                };
                let d = p.bezier(&v, false);
                p.shape(&d, false, true);
            }
            3 | 86 => {
                let v = if kind == 3 {
                    pts32(n, 28)
                } else {
                    pts16(n, 28)
                };
                let d = p.poly(&v, true);
                p.shape(&d, true, true);
            }
            4 | 87 => {
                let v = if kind == 4 {
                    pts32(n, 28)
                } else {
                    pts16(n, 28)
                };
                let d = p.poly(&v, false);
                p.shape(&d, false, true);
            }
            5 | 88 => {
                let v = if kind == 5 {
                    pts32(n, 28)
                } else {
                    pts16(n, 28)
                };
                let mut d = p.bezier(&v, true);
                // Süren yol koparılmaz.
                if p.path
                    .as_ref()
                    .is_some_and(|s| !s.is_empty() && !s.ends_with('Z'))
                {
                    if let Some(c) = d.find('C') {
                        d = d[c..].to_owned();
                    }
                }
                p.shape(&d, false, true);
                p.s.at = v.last().copied().unwrap_or(p.s.at);
            }
            6 | 89 => {
                let v = if kind == 6 {
                    pts32(n, 28)
                } else {
                    pts16(n, 28)
                };
                v.into_iter().for_each(|q| p.line_to(q));
            }
            7 | 8 | 90 | 91 => {
                let polys = (r.u32(24) as usize).min(rec.len() / 4);
                let sizes = (0..polys).map(|k| r.u32(32 + k * 4) as usize);
                let (from, filled) = (32 + polys * 4, matches!(kind, 8 | 91));
                let d = if kind < 9 {
                    p.polys(sizes, pts32, from, 8, filled)
                } else {
                    p.polys(sizes, pts16, from, 4, filled)
                };
                p.shape(&d, filled, true);
            }
            59 => p.path = Some(String::new()),
            61 => {
                if let Some(d) = &mut p.path {
                    d.push('Z');
                }
            }
            62..=64 => {
                if let Some(d) = p.path.take() {
                    p.shape(&d, kind != 64, kind != 62);
                }
            }
            68 => p.path = None,
            83 | 84 => {
                let count = (r.u32(44) as usize).min(rec.len());
                let at = r.u32(48) as usize;
                let text = if kind == 84 {
                    let u: Vec<u16> = (0..count).map(|k| r.u16(at + k * 2) as u16).collect();
                    String::from_utf16_lossy(&u)
                } else {
                    p.spell(rec.get(at..at + count))
                };
                p.behind(r.u32(52), [56, 60, 64, 68].map(|i| r.i32(i)));
                // Harf numarası (glyph index) yazıya çevrilemez.
                if r.u32(52) & 0x10 == 0 {
                    p.write(r.i32(36), r.i32(40), &text);
                }
            }
            76 | 77 | 81 | 114 => {
                let dest = if kind == 81 {
                    [r.i32(24), r.i32(28), r.i32(72), r.i32(76)]
                } else {
                    [r.i32(24), r.i32(28), r.i32(32), r.i32(36)]
                };
                let (hi, bi) = if kind == 81 { (48, 56) } else { (84, 92) };
                let (h, hs) = (r.u32(hi) as usize, r.u32(hi + 4) as usize);
                let (b, bs) = (r.u32(bi) as usize, r.u32(bi + 4) as usize);
                let dib = rec
                    .get(h..h.saturating_add(hs))
                    .zip(rec.get(b..b.saturating_add(bs)));
                match dib.filter(|(h, b)| !h.is_empty() && !b.is_empty()) {
                    Some((h, b)) => {
                        if let Some(img) = bitmap(h, b, kind == 114) {
                            let rop = if kind == 81 {
                                r.u32(68)
                            } else if kind == 114 {
                                0
                            } else {
                                r.u32(40)
                            };
                            p.stamp(dest, img, rop);
                        }
                    }
                    None if kind == 76 => p.paint(dest, r.u32(40)),
                    None => {}
                }
            }
            _ => {}
        }
    }
    if p.out.is_empty() {
        p.out = super::emfplus::drawing(data, depth, budget);
    }
    let to_device = |v: f64, d: f64, m: f64| if m > 0.0 { v / 100.0 * d / m } else { v };
    let f = [
        to_device(frame[0], dx, mx),
        to_device(frame[1], dy, my),
        to_device(frame[2], dx, mx),
        to_device(frame[3], dy, my),
    ];
    let good = f[2] > f[0] && f[3] > f[1];
    p.finish(Some(if good { f } else { bounds }).filter(|b| b[2] > b[0] && b[3] > b[1]))
}

fn wmf(data: &[u8], budget: &Budget) -> Option<String> {
    let mut p = Pad::new(budget);
    p.s.mode = 8;
    p.s.view = [0.0, 0.0, 1.0, 1.0];
    p.s.win = [0.0, 0.0, 1.0, 1.0];
    let head = Bytes(data);
    let placed = data.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]);
    let mut i = if placed { 22 } else { 0 } + 18;
    let mut frame = placed.then(|| [6, 8, 10, 12].map(|i| head.i16(i)));
    let mut window = [0.0; 4];
    for n in 0..=MAX_RECORDS {
        let size = (head.u32(i) as usize).saturating_mul(2);
        let kind = head.u16(i + 4);
        if size < 6 || kind == 0 || budget.full(p.out.len()) {
            break;
        }
        if n == MAX_RECORDS {
            budget.cut();
            break;
        }
        let Some(rec) = data.get(i..i.saturating_add(size)) else {
            break;
        };
        i += size;
        let r = Bytes(rec);
        // Parametreler ters sıradadır; `a(0)` ilk yazılandır.
        let a = |k: usize| r.i16(6 + k * 2);
        let pts = |n: usize, at: usize| -> Vec<(f64, f64)> {
            (0..n.min(room(size, at, 4)))
                .map(|k| (r.i16(at + k * 4), r.i16(at + k * 4 + 2)))
                .collect()
        };
        match kind {
            0x20B => {
                (window[1], window[0]) = (a(0), a(1));
            }
            0x20C => {
                (window[3], window[2]) = (a(0), a(1));
                // Eksi boyut: eksen terstir (y yukarı büyür).
                p.s.view = [0.0, 0.0, 1f64.copysign(a(1)), 1f64.copysign(a(0))];
            }
            0x1E if p.saved.len() < 1000 => p.saved.push(p.s.clone()),
            0x127 => {
                if let Some(s) = p.saved.pop() {
                    p.s = s;
                }
            }
            0x12D => p.select(r.u16(6)),
            0x1F0 => {
                if let Some(o) = p.objects.get_mut(r.u16(6) as usize) {
                    *o = None;
                }
            }
            0x2FA => {
                let style = r.u16(6);
                p.create(
                    None,
                    Object::Pen {
                        color: (style & 0xF != 5).then(|| r.color(12)),
                        width: a(1).abs(),
                        dash: (1..=4).contains(&(style & 0xF)),
                    },
                );
            }
            0x2FC => p.create(None, Object::Brush((r.u16(6) != 1).then(|| r.color(8)))),
            0x2FB => {
                let name: String = rec
                    .get(24..)
                    .unwrap_or(&[])
                    .iter()
                    .take_while(|b| **b != 0)
                    .take(32)
                    .map(|b| char::from(*b))
                    .collect();
                p.create(
                    None,
                    Object::Font {
                        height: a(0),
                        turn: a(2) / 10.0,
                        bold: a(4) >= 600.0,
                        italic: rec.get(16).is_some_and(|b| *b != 0),
                        charset: rec.get(19).copied().unwrap_or(0),
                        family: name,
                    },
                );
            }
            0xF7 | 0x142 | 0x1F9 | 0x6FF => p.create(None, Object::Other),
            0x106 => p.s.even_odd = r.u16(6) != 2,
            0x12E => p.s.align = r.u16(6),
            0x201 => p.s.back = r.color(6),
            0x209 => p.s.text = r.color(6),
            0x214 => p.s.at = (a(1), a(0)),
            0x213 => p.line_to((a(1), a(0))),
            0x324 | 0x325 => {
                let v = pts(r.u16(6) as usize, 8);
                let closed = kind == 0x324;
                let d = p.poly(&v, closed);
                p.shape(&d, closed, true);
            }
            0x538 => {
                let n = (r.u16(6) as usize).min(rec.len() / 2);
                let sizes = (0..n).map(|k| r.u16(8 + k * 2) as usize);
                let d = p.polys(sizes, pts, 8 + n * 2, 4, true);
                p.shape(&d, true, true);
            }
            0x41B | 0x61C => {
                let o = if kind == 0x61C { 2 } else { 0 };
                let (b, x, t, l) = (a(o), a(o + 1), a(o + 2), a(o + 3));
                let d = p.poly(&[(l, t), (x, t), (x, b), (l, b)], true);
                p.shape(&d, true, true);
            }
            0x418 => p.ellipse([a(3), a(2), a(1), a(0)]),
            0x817 | 0x81A | 0x830 => {
                let kind = match kind {
                    0x817 => Arc::Open,
                    0x81A => Arc::Pie,
                    _ => Arc::Chord,
                };
                let area = [a(7), a(6), a(5), a(4)];
                p.arc(area, (a(3), a(2)), (a(1), a(0)), kind);
            }
            0x521 => {
                let n = r.u16(6) as usize;
                let text = p.spell(rec.get(8..8 + n));
                let at = 8 + n.div_ceil(2) * 2;
                p.write(r.i16(at + 2), r.i16(at), &text);
            }
            0xA32 => {
                let n = r.u16(10) as usize;
                let at = if r.u16(12) & 6 != 0 { 22 } else { 14 };
                let text = p.spell(rec.get(at..at + n));
                p.behind(r.u16(12), [14, 16, 18, 20].map(|i| r.i16(i)));
                p.write(a(1), a(0), &text);
            }
            // Desenle doldurma: gömülü slayt ve düğmelerin zemini böyle çizilir.
            0x61D => p.paint([a(5), a(4), a(3), a(2)], r.u32(6)),
            0xB41 | 0xF43 | 0x940 => {
                // ROP, (kullanım), kaynak y/x…, hedef yükseklik, genişlik, y, x, sonra DIB.
                let (from, dest) = match kind {
                    0xB41 => (26, [a(9), a(8), a(7), a(6)]),
                    0xF43 => (28, [a(10), a(9), a(8), a(7)]),
                    _ => (22, [a(7), a(6), a(5), a(4)]),
                };
                let dib = rec.get(from..).unwrap_or(&[]);
                if dib.len() > 40 {
                    let h = Bytes(dib);
                    let bits = h.u16(14);
                    let used = h.u32(32) as usize;
                    let colors = if bits <= 8 {
                        if used == 0 {
                            1 << bits
                        } else {
                            used.min(256)
                        }
                    } else {
                        0
                    };
                    let split = (h.u32(0) as usize).saturating_add(colors * 4);
                    if let (Some(a), Some(b)) = (dib.get(..split), dib.get(split..)) {
                        if let Some(img) = bitmap(a, b, false) {
                            p.stamp(dest, img, r.u32(6));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Yer bilgisi ile pencere farklı birimlerde olabilir; çizim penceredekidir.
    if window[2] != 0.0 && window[3] != 0.0 {
        let (l, t) = (
            window[0] * 1f64.copysign(window[2]),
            window[1] * 1f64.copysign(window[3]),
        );
        frame = Some([l, t, l + window[2].abs(), t + window[3].abs()]);
    }
    p.finish(frame)
}

/// Aygıttan bağımsız bit eşlem. `alpha`: önceden çarpılmış saydamlıklı 32 bit.
fn bitmap(head: &[u8], bits: &[u8], alpha: bool) -> Option<image::DynamicImage> {
    let h = Bytes(head);
    let (w, height) = (h.u32(4), h.u32(8) as i32);
    let rows = height.unsigned_abs();
    if w == 0 || rows == 0 || u64::from(w) * u64::from(rows) > 100_000_000 || h.u32(0) < 40 {
        return None;
    }
    Some(if alpha && h.u16(14) == 32 {
        let need = (w as usize).checked_mul(rows as usize)?.checked_mul(4)?;
        let src = bits.get(..need)?;
        let mut out = image::RgbaImage::new(w, rows);
        for (x, y, px) in out.enumerate_pixels_mut() {
            let sy = if height > 0 { rows - 1 - y } else { y };
            let i = (sy as usize * w as usize + x as usize) * 4;
            let a = src[i + 3];
            let un = |c: u8| {
                if a == 0 {
                    0
                } else {
                    (u32::from(c) * 255 / u32::from(a)).min(255) as u8
                }
            };
            *px = image::Rgba([un(src[i + 2]), un(src[i + 1]), un(src[i]), a]);
        }
        image::DynamicImage::ImageRgba8(out)
    } else {
        // Dosya başlığı eklenince sıradan bir BMP'dir.
        let offset = 14 + head.len();
        let mut bmp = b"BM".to_vec();
        bmp.extend(((offset + bits.len()) as u32).to_le_bytes());
        bmp.extend([0; 4]);
        bmp.extend((offset as u32).to_le_bytes());
        bmp.extend_from_slice(head);
        bmp.extend_from_slice(bits);
        image::load_from_memory_with_format(&bmp, image::ImageFormat::Bmp).ok()?
    })
}

pub(super) fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for k in 0..4 {
            out.push(if k <= c.len() {
                char::from(A[(v >> (18 - 6 * k)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warning::{Warning, Warnings};

    fn to_svg(data: &[u8]) -> Option<String> {
        super::to_svg(data, &Budget::default())
    }

    /// Tek kayıtlık WMF.
    fn wmf_of(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = vec![1, 0, 9, 0];
        out.resize(18, 0);
        out.extend((3 + body.len() as u32 / 2).to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(body);
        out
    }

    /// Kayıtlarıyla EMF; kutusu 100 × 100.
    fn emf_of(records: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0u8; 88];
        (out[0], out[4], out[16], out[20]) = (1, 88, 100, 100);
        out[40..44].copy_from_slice(b" EMF");
        for (kind, body) in records {
            out.extend(kind.to_le_bytes());
            out.extend((8 + body.len() as u32).to_le_bytes());
            out.extend(body);
        }
        out
    }

    /// Kaydın içinde olmayan noktalar uydurulmaz: 2 KB'lık dosyada 30.000 çokgenin her biri 65.535
    /// nokta istiyor, motor tek seferde 4,9 GB ayırıyordu.
    #[test]
    fn points_beyond_the_record_are_not_made_up() {
        let bytes = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut v = vec![30_000u16];
        v.resize(1 + 30_000, u16::MAX);
        v.extend([5, 6, 7, 8]);
        let svg = to_svg(
            &[
                wmf_of(0x20C, &bytes(&[50, 50])),
                wmf_of(0x538, &bytes(&v))[18..].to_vec(),
            ]
            .concat(),
        );
        let svg = svg.unwrap();
        assert!(svg.contains(r#"d="M5.00 6.00L7.00 8.00Z""#), "{svg}");
        let many = [
            &[0u32; 4][..],
            &[30_000, 9],
            &[u32::MAX; 30_000],
            &[5, 6, 7, 8],
        ]
        .concat();
        let many = many.iter().flat_map(|v| v.to_le_bytes()).collect();
        let svg = to_svg(&emf_of(&[(8, many)])).unwrap();
        assert!(svg.contains(r#"d="M5.00 6.00L7.00 8.00Z""#), "{svg}");
    }

    /// Yazı sınırı belgenin bütün çizimleri içindir; aşan yazı çizilmez ve bildirilir.
    #[test]
    fn the_letters_of_all_drawings_are_limited_together() {
        let words = |letters: usize| {
            let mut v = [0u32; 17];
            // Yeri, harf sayısı, yazının kaydın başından uzaklığı.
            (v[7], v[8], v[9], v[10]) = (5, 50, letters as u32, 76);
            let head = v.iter().flat_map(|v| v.to_le_bytes());
            (
                84,
                head.chain([b'a', 0].repeat(letters)).collect::<Vec<u8>>(),
            )
        };
        let draw = |letters: usize, budget: &Budget| {
            let shape = (43, [1, 0, 0, 0].repeat(4));
            let svg = super::to_svg(&emf_of(&[shape, words(letters)]), budget).unwrap();
            let mut warn = Warnings::default();
            budget.report(&mut warn);
            (svg.matches('a').count() > letters, warn.into_vec())
        };
        let budget = Budget::default();
        assert_eq!(draw(200_000, &budget), (true, vec![]));
        assert_eq!(
            draw(200_000, &budget),
            (false, vec![Warning::UnsupportedImage])
        );
        // Başka belgenin payına dokunmaz.
        assert_eq!(draw(200_000, &Budget::default()), (true, vec![]));
    }

    #[test]
    fn base64_padding() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    /// Eski Excel'den yapıştırılan pasta grafiğinin dilimleri; saat yönünün tersine gider.
    #[test]
    fn slices_chords_and_arcs_are_drawn() {
        let emf = |kind: u32, clockwise: bool| {
            let mut out = vec![0u8; 88];
            out[0] = 1;
            out[4] = 88;
            out[40..44].copy_from_slice(b" EMF");
            let mut add = |kind: u32, v: &[i32]| {
                out.extend(kind.to_le_bytes());
                out.extend((8 + v.len() as u32 * 4).to_le_bytes());
                v.iter().for_each(|x| out.extend(x.to_le_bytes()));
            };
            add(57, &[1 + i32::from(clockwise)]);
            // Kutu; sağdan (saat 3) başlar, üstte (saat 12) biter.
            add(kind, &[0, 0, 200, 100, 200, 50, 100, 0]);
            add(14, &[0, 0, 20]);
            to_svg(&out).unwrap()
        };
        let path = |svg: &str| {
            let d = svg.split("<path d=\"").nth(1).unwrap();
            d.split('"').next().unwrap().to_owned()
        };
        // Sağ üst çeyrek: 18 parça, sonra orta.
        let pie = path(&emf(47, false));
        assert!(pie.starts_with("M200.00 50.00L199.62 45.64L"), "{pie}");
        assert!(pie.ends_with("L100.00 0.00L100.00 50.00Z"), "{pie}");
        assert_eq!(pie.matches('L').count(), 19);
        // Saat yönünde öteki üç çeyrek.
        let rest = path(&emf(47, true));
        assert!(rest.starts_with("M200.00 50.00L199.62 54.36L"), "{rest}");
        assert_eq!(rest.matches('L').count(), 55);
        assert!(path(&emf(46, false)).ends_with("L100.00 0.00Z"));
        let open = emf(45, false);
        assert!(path(&open).ends_with("L100.00 0.00") && open.contains("fill=\"none\""));
        // Kalemin durduğu yerden başlayan yay parça parça yazılır.
        let on = emf(55, false);
        assert_eq!(path(&on), "M0.00 0.00L200.00 50.00");
        assert!(on.contains("L100.00 0.00\""), "{on}");
        // WMF: parametreler ters sıradadır (bitiş y, x; başlangıç y, x; alt, sağ, üst, sol).
        let mut wmf = vec![1, 0, 9, 0];
        wmf.resize(18, 0);
        let v = [0i16, 100, 50, 200, 100, 200, 0, 0];
        wmf.extend((3 + v.len() as u32).to_le_bytes());
        wmf.extend(0x81Au16.to_le_bytes());
        v.iter().for_each(|x| wmf.extend(x.to_le_bytes()));
        assert_eq!(path(&to_svg(&wmf).unwrap()), pie);
    }

    /// Eski (WMF) çizimin düz şekilleri: çokgen, kırık çizgi, çok parçalı çokgen, kutu, elips.
    #[test]
    fn plain_shapes_are_drawn() {
        let draw = |kind: u16, v: &[i16]| {
            let mut wmf = vec![1, 0, 9, 0];
            wmf.resize(18, 0);
            let mut add = |kind: u16, v: &[i16]| {
                wmf.extend((3 + v.len() as u32).to_le_bytes());
                wmf.extend(kind.to_le_bytes());
                v.iter().for_each(|x| wmf.extend(x.to_le_bytes()));
            };
            // Kırmızı fırça, 3 birimlik mavi kalem.
            add(0x2FC, &[0, 0x00FF, 0, 0]);
            add(0x12D, &[0]);
            add(0x2FA, &[0, 3, 0, 0, 0x00FF]);
            add(0x12D, &[1]);
            add(kind, v);
            let svg = to_svg(&wmf).unwrap();
            let path = svg.split("<path ").nth(1).unwrap();
            path.split("/>").next().unwrap().to_owned()
        };
        let pen = r##" stroke="#0000ff" stroke-width="3.00""##;
        // Söylenmemişse üst üste binen yerler bir dolu bir boştur (Windows'un ilk ayarı).
        let full = |d: &str| format!(r##"d="{d}" fill="#ff0000" fill-rule="evenodd"{pen}"##);
        // Nokta sayısı, sonra x ve y'ler.
        let points = [3, 1, 2, 30, 4, 5, 60];
        assert_eq!(
            draw(0x324, &points),
            full("M1.00 2.00L30.00 4.00L5.00 60.00Z")
        );
        assert_eq!(
            draw(0x325, &points),
            format!(r#"d="M1.00 2.00L30.00 4.00L5.00 60.00" fill="none"{pen}"#)
        );
        // Parça sayısı, parçaların nokta sayıları, sonra hepsinin noktaları.
        assert_eq!(
            draw(0x538, &[2, 3, 3, 0, 0, 9, 0, 0, 9, 20, 20, 29, 20, 20, 29]),
            full("M0.00 0.00L9.00 0.00L0.00 9.00ZM20.00 20.00L29.00 20.00L20.00 29.00Z")
        );
        // Kenarlar ters sırada yazılır: alt, sağ, üst, sol. Yuvarlak kutuda önce köşenin boyu vardır.
        let area = full("M10.00 20.00L110.00 20.00L110.00 70.00L10.00 70.00Z");
        assert_eq!(draw(0x41B, &[70, 110, 20, 10]), area);
        assert_eq!(draw(0x61C, &[5, 5, 70, 110, 20, 10]), area);
        let round = draw(0x418, &[70, 110, 20, 10]);
        for at in [
            "M110.00 45.00L",
            "L60.00 70.00L",
            "L10.00 45.00L",
            "L60.00 20.00L",
        ] {
            assert!(round.contains(at), "{at} {round}");
        }
    }

    /// Yeni (EMF) çizimde fırçalar numarayla saklanır, eksenler çevrilip büyütülebilir, çerçeve
    /// milimetrenin yüzde biriyle yazılır.
    #[test]
    fn numbered_brushes_and_turned_axes_are_followed() {
        let mut out = vec![0u8; 88];
        out[0] = 1;
        out[4] = 88;
        out[40..44].copy_from_slice(b" EMF");
        // Çerçeve 50 × 25 mm; aygıt 1000 × 500 noktada 500 × 250 mm.
        for (at, v) in [
            (32, 5000u32),
            (36, 2500),
            (72, 1000),
            (76, 500),
            (80, 500),
            (84, 250),
        ] {
            out[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        let mut add = |kind: u32, v: &[u32]| {
            out.extend(kind.to_le_bytes());
            out.extend((8 + v.len() as u32 * 4).to_le_bytes());
            v.iter().for_each(|x| out.extend(x.to_le_bytes()));
        };
        // 3 numaralı yeşil fırça seçilir.
        add(39, &[3, 0, 0x0000_FF00, 0]);
        add(37, &[3]);
        // x iki, y üç kat büyür; 5 sağa, 7 aşağı kayar.
        add(35, &[2.0f32, 0.0, 0.0, 3.0, 5.0, 7.0].map(f32::to_bits));
        add(43, &[10, 10, 20, 30]);
        add(14, &[0, 0, 20]);
        let svg = to_svg(&out).unwrap();
        assert!(svg.contains(r#"viewBox="0.00 0.00 100.00 50.00""#), "{svg}");
        assert!(
            svg.contains(
                r##"d="M25.00 37.00L45.00 37.00L45.00 97.00L25.00 97.00Z" fill="#00ff00""##
            ),
            "{svg}"
        );
    }

    /// Çizimin içindeki resim alttan üste, mavi-yeşil-kırmızı sırasıyla ve dörde tamamlanan satırlarla durur.
    #[test]
    fn a_stored_bitmap_keeps_its_pixels() {
        let mut head = vec![];
        for v in [40u32, 1, 2, 1 | 24 << 16, 0, 0, 0, 0, 0, 0] {
            head.extend(v.to_le_bytes());
        }
        let bits = [1, 2, 3, 0, 40, 50, 60, 0];
        let img = bitmap(&head, &bits, false).unwrap().to_rgb8();
        assert_eq!((img.width(), img.height()), (1, 2));
        assert_eq!(img.get_pixel(0, 0).0, [60, 50, 40]);
        assert_eq!(img.get_pixel(0, 1).0, [3, 2, 1]);
    }

    /// Gömülü slaytların ve düğmelerin zemini: desenle doldurma ve yazının arkasındaki düz kutu.
    #[test]
    fn grounds_are_painted() {
        let mut wmf = vec![1, 0, 9, 0];
        wmf.resize(18, 0);
        let mut add = |kind: u16, v: &[i16]| {
            wmf.extend((3 + v.len() as u32).to_le_bytes());
            wmf.extend(kind.to_le_bytes());
            v.iter().for_each(|x| wmf.extend(x.to_le_bytes()));
        };
        // Kırmızı fırça; 100 × 50'lik kutu (işlem, boy, en, y, x).
        add(0x2FC, &[0, 0x00FF, 0, 0]);
        add(0x12D, &[0]);
        add(0x61D, &[0x21, 0xF0, 50, 100, 5, 10]);
        // Yeşil zemin; yazı kaydı kutusunu (sol, üst, sağ, alt) onunla doldurur.
        add(0x201, &[-256, 0]);
        let letter = i16::from(b'a');
        add(0xA32, &[7, 3, 1, 2, 0, 0, 40, 20, letter]);
        let svg = to_svg(&wmf).unwrap();
        let first =
            r##"<path d="M10.00 5.00L110.00 5.00L110.00 55.00L10.00 55.00Z" fill="#ff0000"/>"##;
        assert!(svg.contains(first), "{svg}");
        let box_at = svg.find(r##"L0.00 20.00Z" fill="#00ff00"/>"##).unwrap();
        assert!(box_at < svg.find(">a<").unwrap(), "{svg}");
        // Kutusunu doldurmayan yazı (0) yalnız yazıdır; EMF'de de kural aynıdır.
        let emf = |options: i32| {
            let mut out = vec![0u8; 88];
            out[0] = 1;
            out[4] = 88;
            out[40..44].copy_from_slice(b" EMF");
            let mut add = |kind: u32, v: &[i32]| {
                out.extend(kind.to_le_bytes());
                out.extend((8 + v.len() as u32 * 4).to_le_bytes());
                v.iter().for_each(|x| out.extend(x.to_le_bytes()));
            };
            add(25, &[0x00FF_0000]);
            let v = [
                0, 0, 9, 9, 1, 0, 0, 5, 5, 1, 76, options, 0, 0, 30, 10, 0, 0x61,
            ];
            add(84, &v);
            add(14, &[0, 0, 20]);
            to_svg(&out).unwrap()
        };
        assert!(emf(2).contains(r##"L0.00 10.00Z" fill="#0000ff"/>"##));
        assert!(emf(0).contains(">a<") && !emf(0).contains("#0000ff"));
    }

    /// Gömülü nesnelerin önizlemesinde yazı, yazı tipinin harf takımındandır (162: Türkçe).
    #[test]
    fn letters_are_read_in_the_set_of_their_font() {
        let svg = |charset: u8| {
            let mut wmf = vec![1, 0, 9, 0];
            wmf.resize(18, 0);
            let mut add = |kind: u16, v: &[u8]| {
                wmf.extend((3 + v.len() as u32 / 2).to_le_bytes());
                wmf.extend(kind.to_le_bytes());
                wmf.extend(v);
            };
            let mut font = vec![0u8; 26];
            font[0] = 12;
            font[13] = charset;
            font[18..23].copy_from_slice(b"Arial");
            add(0x2FB, &font);
            add(0x12D, &[0, 0]);
            // Yer (y, x), harf sayısı, ayarlar, yazı: "ağış".
            add(0xA32, &[9, 0, 5, 0, 4, 0, 0, 0, 0x61, 0xF0, 0xFD, 0xFE]);
            to_svg(&wmf).unwrap()
        };
        assert!(svg(162).contains(">ağış<"), "{}", svg(162));
        assert!(svg(0).contains(">aðýþ<"));
    }

    /// Eski formüllerin Symbol harfleri (0xE5 = Σ) Unicode karşılıklarıyla yazılır.
    #[test]
    fn symbol_letters_are_translated() {
        let budget = Budget::default();
        let mut p = Pad::new(&budget);
        p.s.font = (12.0, false, false, "Symbol".into(), 0.0);
        p.write(0.0, 0.0, "å a");
        assert!(p.out.contains(">∑ α<") && p.out.contains("DejaVu Sans"));
        p.s.font.3 = "Arial".into();
        p.write(0.0, 0.0, "å");
        assert!(p.out.contains(">å<"));
    }

    /// Mac'te yapıştırılan çizim: EMF'nin ikinci kaydı, aslını PDF olarak taşır.
    #[test]
    fn the_pdf_original_inside_is_found() {
        let pdf = b"%PDF-1.3 asil";
        let mut emf = vec![0u8; 88];
        emf[0] = 1;
        emf[4] = 88;
        emf[40..44].copy_from_slice(b" EMF");
        let mut rec: Vec<u8> = vec![];
        let size = 56 + pdf.len() as u32;
        for v in [70, size, size - 12] {
            rec.extend(u32::to_le_bytes(v));
        }
        rec.extend(b"GDIC");
        // Tür, çerçeve, biçim sayısı; imza, sürüm, boy ve "GDIC"ten uzaklık.
        for v in [
            0x4000_0004,
            0,
            0,
            9,
            9,
            1,
            0x5044_4620,
            1,
            pdf.len() as u32,
            44,
        ] {
            rec.extend(u32::to_le_bytes(v));
        }
        rec.extend(pdf);
        emf.extend(rec);
        assert_eq!(inner_pdf(&emf), Some(&pdf[..]));
        assert_eq!(inner_pdf(pdf), Some(&pdf[..]));
        for n in 0..emf.len() {
            assert_eq!(inner_pdf(&emf[..n]), None, "{n}");
        }
        // Yeri dosyanın dışını gösteriyor.
        let at = 88 + 52;
        emf[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(inner_pdf(&emf), None);
    }

    #[test]
    fn broken_files_end_quietly() {
        assert_eq!(to_svg(b""), None);
        let mut emf = vec![0u8; 200];
        emf[0] = 1;
        emf[4] = 100;
        emf[40..44].copy_from_slice(b" EMF");
        assert_eq!(to_svg(&emf), None);
        // Rastgele baytlar paniğe yol açmamalı.
        let mut seed = 7u64;
        for round in 0..3000 {
            let mut f = emf.clone();
            if round % 2 == 0 {
                f = [&[1, 0, 9, 0][..], &[0; 14]].concat();
            }
            for _ in 0..60 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let kinds = [
                    2u32, 27, 54, 76, 81, 82, 84, 86, 91, 95, 114, 36, 59, 88, 0xB41, 0xA32, 0x538,
                    0x2FB,
                ];
                let k = kinds[(seed % kinds.len() as u64) as usize];
                let len = 40 + (seed >> 8) % 90 * 4;
                let start = f.len();
                if round % 2 == 0 {
                    f.extend(((len / 2) as u32).to_le_bytes());
                    f.extend((k as u16).to_le_bytes());
                } else {
                    f.extend(k.to_le_bytes());
                    f.extend((len as u32).to_le_bytes());
                }
                while f.len() < start + len as usize {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                    f.push((seed >> 33) as u8 & if seed & 64 == 0 { 0x0F } else { 0xFF });
                }
            }
            to_svg(&f);
        }
    }
}
