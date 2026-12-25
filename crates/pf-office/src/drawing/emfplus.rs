//! EMF+ (GDI+ kayıtları) → SVG. Çoğu EMF aynı çizimi eski kayıtlarla da taşır; bu okuyucu yalnız
//! eski kaydı olmayanlar içindir (Mac'ten yapıştırılan resimler, .NET programlarının çizimleri).
//! Kırpma ve etkiler uygulanmaz.

use std::fmt::Write;
use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use super::budget::Budget;
use super::metafile::{base64, clean_family, escape, Bytes, MAX_DOTS};

const MAX_RECORDS: usize = 200_000;
/// Bir nesnenin en büyük boyu.
const MAX_OBJECT: usize = 256 * 1024 * 1024;
const MAX_DEPTH: usize = 3;

type Matrix = [f64; 6];
type Dot = (f64, f64);

const SAME: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// Renk ve örtücülük.
#[derive(Clone, Debug)]
struct Ink(String, f64);

#[derive(Clone, Debug)]
enum Thing {
    Brush(Ink),
    Pen {
        ink: Ink,
        width: f64,
        dash: bool,
    },
    /// Noktalar ve türleri: 0 başla, 1 çizgi, 3 eğri; 0x80 kapat.
    Path(Vec<(Dot, u8)>),
    Image {
        href: String,
        size: Dot,
    },
    Font {
        size: f64,
        bold: bool,
        italic: bool,
        family: String,
    },
    /// Yatay ve düşey dayanak: 0 baş, 1 orta, 2 son.
    Format(u32, u32),
}

struct Page<'b> {
    budget: &'b Budget,
    things: Vec<Option<Thing>>,
    world: Matrix,
    /// Sayfa biriminin aygıt noktası.
    unit: f64,
    dpi: f64,
    saved: Vec<(u32, Matrix, f64)>,
    out: String,
    /// İç içe metafile derinliği.
    depth: usize,
}

/// `data`: EMF. Çizilen bir şey yoksa boş döner; koordinatlar aygıt noktasıdır.
pub(super) fn drawing(data: &[u8], depth: usize, budget: &Budget) -> String {
    let mut p = Page {
        budget,
        things: vec![None; 64],
        world: SAME,
        unit: 1.0,
        dpi: 96.0,
        saved: vec![],
        out: String::new(),
        depth,
    };
    // Birden çok kayda bölünmüş nesne: numarası, türü ve toplanan baytlar.
    let mut part: Option<(usize, u32, Vec<u8>)> = None;
    let head = Bytes(data);
    let mut i = 0;
    let mut left = MAX_RECORDS;
    while left > 0 && !budget.full(p.out.len()) {
        let size = head.u32(i + 4) as usize;
        let Some(rec) = data.get(i..i.saturating_add(size)).filter(|_| size >= 8) else {
            break;
        };
        i += size;
        left -= 1;
        let r = Bytes(rec);
        if r.u32(0) != 70 || rec.get(12..16) != Some(b"EMF+") {
            continue;
        }
        let end = 12usize.saturating_add(r.u32(8) as usize).min(rec.len());
        let mut at = 16;
        while at + 12 <= end && left > 0 && !budget.full(p.out.len()) {
            left -= 1;
            let (kind, flags, full) = (r.u16(at), r.u16(at + 2), r.u32(at + 4) as usize);
            let body = at + 12;
            let len = r.u32(at + 8) as usize;
            let Some(d) = rec
                .get(body..body.saturating_add(len))
                .filter(|_| full >= 12)
            else {
                break;
            };
            at += full;
            if kind != 0x4008 {
                p.record(kind, flags, &Bytes(d));
                continue;
            }
            let (id, sort) = ((flags & 0xFF) as usize, (flags >> 8) & 0x7F);
            if flags & 0x8000 == 0 {
                let whole = match part.take() {
                    Some((n, t, mut all)) if n == id && t == sort => {
                        all.extend(d);
                        all
                    }
                    _ => d.to_vec(),
                };
                p.keep(id, sort, &whole);
                continue;
            }
            // Bölünmüş nesne: başında bütünün boyu yazar.
            let chunk = d.get(4..).unwrap_or(&[]);
            let all = match &mut part {
                Some((n, t, all)) if *n == id && *t == sort => all,
                _ => &mut part.insert((id, sort, vec![])).2,
            };
            if all.len() + chunk.len() > MAX_OBJECT {
                budget.cut();
                return p.out;
            }
            all.extend(chunk);
            if all.len() >= Bytes(d).u32(0) as usize {
                let (id, sort, all) = part.take().expect("az önce konuldu");
                p.keep(id, sort, &all);
            }
        }
    }
    if left == 0 {
        budget.cut();
    }
    p.out
}

fn mul(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
    .map(|v| v.clamp(-1e9, 1e9))
}

fn ink(argb: u32) -> Ink {
    Ink(
        format!("#{:06x}", argb & 0xFF_FFFF),
        f64::from(argb >> 24) / 255.0,
    )
}

impl Ink {
    fn fill(&self) -> String {
        format!(" fill=\"{}\" fill-opacity=\"{:.3}\"", self.0, self.1)
    }
}

/// Fırçanın rengi; geçiş ve desenlerin ortalaması alınır. `at`: fırçanın başı.
fn brush(r: &Bytes, at: usize) -> Ink {
    let mix = |a: u32, b: u32| {
        let of = |s: u32| ((a >> s & 0xFF) + (b >> s & 0xFF)) / 2;
        ink(of(24) << 24 | of(16) << 16 | of(8) << 8 | of(0))
    };
    let d = at + 8;
    match r.u32(at + 4) {
        0 => ink(r.u32(d)),
        1 => mix(r.u32(d + 4), r.u32(d + 8)),
        3 => ink(r.u32(d + 8)),
        4 => mix(r.u32(d + 24), r.u32(d + 28)),
        _ => Ink("#808080".into(), 1.0),
    }
}

/// Noktalar; `small`: iki baytlık tamsayı.
fn dots(r: &Bytes, at: usize, count: usize, small: bool) -> Vec<Dot> {
    let step = if small { 4 } else { 8 };
    (0..count.min(r.0.len() / step).min(MAX_DOTS))
        .map(|k| {
            let i = at + k * step;
            if small {
                (r.i16(i), r.i16(i + 2))
            } else {
                (r.f32(i), r.f32(i + 4))
            }
        })
        .collect()
}

/// Dikdörtgen: sol, üst, en, boy.
fn rect(r: &Bytes, at: usize, small: bool) -> [f64; 4] {
    let d = dots(r, at, 2, small);
    match d.as_slice() {
        [a, b] => [a.0, a.1, b.0, b.1],
        _ => [0.0; 4],
    }
}

fn corners([x, y, w, h]: [f64; 4]) -> Vec<(Dot, u8)> {
    vec![
        ((x, y), 0),
        ((x + w, y), 1),
        ((x + w, y + h), 1),
        ((x, y + h), 0x81),
    ]
}

/// Elips ya da dilim; açılar derece.
fn arc([x, y, w, h]: [f64; 4], from: f64, sweep: f64, pie: bool) -> Vec<(Dot, u8)> {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let sweep = sweep.clamp(-360.0, 360.0);
    let mut out: Vec<(Dot, u8)> = (0..=48)
        .map(|i| {
            let a = (from + sweep * f64::from(i) / 48.0).to_radians();
            let dot = (cx + w / 2.0 * a.cos(), cy + h / 2.0 * a.sin());
            (dot, u8::from(i > 0))
        })
        .collect();
    if pie {
        out.push(((cx, cy), 0x81));
    }
    out
}

impl Page<'_> {
    fn map(&self, (x, y): Dot) -> Dot {
        let w = &self.world;
        let k = self.unit;
        (
            ((x * w[0] + y * w[2] + w[4]) * k).clamp(-1e7, 1e7),
            ((x * w[1] + y * w[3] + w[5]) * k).clamp(-1e7, 1e7),
        )
    }

    fn size(&self) -> f64 {
        let w = &self.world;
        (w[0] * w[3] - w[1] * w[2]).abs().sqrt() * self.unit
    }

    fn thing(&self, id: u32) -> Option<&Thing> {
        self.things.get((id & 0xFF) as usize)?.as_ref()
    }

    /// `flat`: numara değil, rengin kendisi.
    fn ink(&self, id: u32, flat: bool) -> Option<Ink> {
        if flat {
            return Some(ink(id));
        }
        match self.thing(id)? {
            Thing::Brush(i) => Some(i.clone()),
            _ => None,
        }
    }

    fn outline(&self, path: &[(Dot, u8)]) -> String {
        let mut d = String::new();
        let mut i = 0;
        while let Some((p, kind)) = path.get(i) {
            if self.budget.full(d.len()) {
                break;
            }
            let a = self.map(*p);
            let mut last = *kind;
            match kind & 7 {
                0 => {
                    let _ = write!(d, "M{:.2} {:.2}", a.0, a.1);
                }
                3 if !d.is_empty() => {
                    let get = |k: usize| path.get(i + k).map(|p| (self.map(p.0), p.1));
                    let (Some((b, _)), Some((c, end))) = (get(1), get(2)) else {
                        break;
                    };
                    let _ = write!(
                        d,
                        "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                        a.0, a.1, b.0, b.1, c.0, c.1
                    );
                    last = end;
                    i += 2;
                }
                _ => {
                    let op = if d.is_empty() { 'M' } else { 'L' };
                    let _ = write!(d, "{op}{:.2} {:.2}", a.0, a.1);
                }
            }
            if last & 0x80 != 0 {
                d.push('Z');
            }
            i += 1;
        }
        d
    }

    fn fill(&mut self, path: &[(Dot, u8)], ink: Option<Ink>) {
        let d = self.outline(path);
        if let Some(i) = ink.filter(|_| !d.is_empty()) {
            let _ = write!(
                self.out,
                "<path d=\"{d}\" fill-rule=\"evenodd\" stroke=\"none\"{}/>",
                i.fill()
            );
        }
    }

    fn line(&mut self, path: &[(Dot, u8)], pen: u32) {
        let d = self.outline(path);
        let Some(Thing::Pen { ink, width, dash }) = self.thing(pen).cloned() else {
            return;
        };
        if d.is_empty() {
            return;
        }
        let w = (width * self.size()).clamp(0.5, 10_000.0);
        let dash = if dash {
            format!(" stroke-dasharray=\"{:.1}\"", w * 3.0)
        } else {
            String::new()
        };
        let _ = write!(
            self.out,
            "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{w:.2}\"{dash}/>",
            ink.0, ink.1
        );
    }

    /// Resmi `src` parçasıyla, üç köşesi verilen paralelkenara koyar.
    fn picture(&mut self, id: u32, src: [f64; 4], [a, b, c]: [Dot; 3]) {
        let Some(Thing::Image { href, size }) = self.thing(id) else {
            return;
        };
        let (a, b, c) = (self.map(a), self.map(b), self.map(c));
        let [x, y, w, h] = src;
        if w.abs() < 1e-6 || h.abs() < 1e-6 {
            return;
        }
        // İç koordinatlar kaynak noktasıdır; kaynağın dışı görünmez.
        let m = [
            (b.0 - a.0) / w,
            (b.1 - a.1) / w,
            (c.0 - a.0) / h,
            (c.1 - a.1) / h,
        ];
        let code = format!(
            "<g transform=\"matrix({:.6} {:.6} {:.6} {:.6} {:.3} {:.3})\"><svg width=\"{w:.3}\" height=\"{h:.3}\" viewBox=\"{x:.3} {y:.3} {w:.3} {h:.3}\" preserveAspectRatio=\"none\"><image width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\" href=\"{href}\"/></svg></g>",
            m[0], m[1], m[2], m[3], a.0, a.1, size.0, size.1
        );
        self.out.push_str(&code);
    }

    fn write(&mut self, font: u32, ink: Option<Ink>, at: Dot, side: u32, text: &str) {
        let Some(Thing::Font {
            size,
            bold,
            italic,
            family,
        }) = self.thing(font).cloned()
        else {
            return;
        };
        let Some(ink) = ink.filter(|_| !text.trim().is_empty()) else {
            return;
        };
        if !self.budget.text(text.chars().count()) {
            return;
        }
        let (x, y) = self.map(at);
        let turn = self.world[1].atan2(self.world[0]).to_degrees();
        let size = (size * self.size()).clamp(0.5, 5000.0);
        let _ = write!(
            self.out,
            "<text x=\"{x:.2}\" y=\"{y:.2}\" font-family=\"{}, Liberation Sans, DejaVu Sans\" font-size=\"{size:.2}\" text-anchor=\"{}\"{}{}{}{}>{}</text>",
            clean_family(&family),
            ["start", "middle", "end"][side.min(2) as usize],
            ink.fill(),
            if bold { " font-weight=\"bold\"" } else { "" },
            if italic { " font-style=\"italic\"" } else { "" },
            if turn.abs() > 0.05 {
                format!(" transform=\"rotate({turn:.1} {x:.2} {y:.2})\"")
            } else {
                String::new()
            },
            escape(text)
        );
    }

    fn record(&mut self, kind: u32, flags: u32, r: &Bytes) {
        let (flat, small) = (flags & 0x8000 != 0, flags & 0x4000 != 0);
        let count = |at: usize| r.u32(at) as usize;
        let step = if small { 8 } else { 16 };
        match kind {
            0x4001 => self.dpi = f64::from(r.u32(8).clamp(24, 9600)),
            0x400A | 0x400B => {
                let filled = kind == 0x400A;
                let from = if filled { 8 } else { 4 };
                for k in 0..count(from - 4).min(r.0.len() / step) {
                    if self.budget.full(self.out.len()) {
                        break;
                    }
                    let path = corners(rect(r, from + k * step, small));
                    if filled {
                        self.fill(&path, self.ink(r.u32(0), flat));
                    } else {
                        self.line(&path, flags);
                    }
                }
            }
            0x400C | 0x400D | 0x4019 if flags & 0x0800 == 0 => {
                let filled = kind == 0x400C;
                let from = if filled { 8 } else { 4 };
                let all = dots(r, from, count(from - 4), small);
                let close = filled || kind == 0x400D && flags & 0x2000 != 0;
                let n = all.len();
                let path: Vec<(Dot, u8)> = all
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let step = if kind == 0x4019 { 3 } else { 1 };
                        let end = if close && i + 1 == n { 0x80 } else { 0 };
                        (p, if i == 0 { 0 } else { step } | end)
                    })
                    .collect();
                if filled {
                    self.fill(&path, self.ink(r.u32(0), flat));
                } else {
                    self.line(&path, flags);
                }
            }
            0x400E => {
                let path = arc(rect(r, 4, small), 0.0, 360.0, false);
                self.fill(&path, self.ink(r.u32(0), flat));
            }
            0x400F => self.line(&arc(rect(r, 0, small), 0.0, 360.0, false), flags),
            0x4010 => {
                let path = arc(rect(r, 12, small), r.f32(4), r.f32(8), true);
                self.fill(&path, self.ink(r.u32(0), flat));
            }
            0x4011 | 0x4012 => {
                let path = arc(rect(r, 8, small), r.f32(0), r.f32(4), kind == 0x4011);
                self.line(&path, flags);
            }
            0x4014 | 0x4015 => {
                let Some(Thing::Path(path)) = self.thing(flags).cloned() else {
                    return;
                };
                if kind == 0x4014 {
                    self.fill(&path, self.ink(r.u32(0), flat));
                } else {
                    self.line(&path, r.u32(0));
                }
            }
            0x401A => {
                let [x, y, w, h] = rect(r, 24, small);
                self.picture(flags, rect(r, 8, false), [(x, y), (x + w, y), (x, y + h)]);
            }
            0x401B if flags & 0x0800 == 0 => {
                if let [a, b, c, ..] = dots(r, 28, count(24), small)[..] {
                    self.picture(flags, rect(r, 8, false), [a, b, c]);
                }
            }
            0x401C => {
                let [x, y, w, h] = rect(r, 12, false);
                let text = utf16(r, 28, count(8));
                let (across, down) = match self.thing(r.u32(4)) {
                    Some(Thing::Format(a, d)) => (*a, *d),
                    _ => (0, 0),
                };
                let Some(Thing::Font { size, .. }) = self.thing(flags) else {
                    return;
                };
                let tall = size * 1.2;
                let left = x + w * f64::from(across.min(2)) / 2.0;
                let top = y + (h - tall) * f64::from(down.min(2)) / 2.0;
                let at = (left, top + size * 0.95);
                self.write(flags, self.ink(r.u32(0), flat), at, across, &text);
            }
            // Harf numarası taşıyan yazı okunamaz.
            0x4036 if r.u32(4) & 1 != 0 => {
                let n = count(12);
                let text = utf16(r, 16, n);
                let at = dots(r, 16 + n.min(r.0.len()) * 2, 1, false);
                if let Some(at) = at.first() {
                    self.write(flags, self.ink(r.u32(0), flat), *at, 0, &text);
                }
            }
            0x4025 | 0x4027 | 0x4028 if self.saved.len() < 1000 => {
                self.saved.push((r.u32(0), self.world, self.unit));
            }
            0x4026 | 0x4029 => {
                if let Some(i) = self.saved.iter().rposition(|s| s.0 == r.u32(0)) {
                    (_, self.world, self.unit) = self.saved[i];
                    self.saved.truncate(i);
                }
            }
            0x402A => self.world = std::array::from_fn(|i| r.f32(i * 4)),
            0x402B => self.world = SAME,
            0x402C..=0x402F => {
                let m = match kind {
                    0x402C => std::array::from_fn(|i| r.f32(i * 4)),
                    0x402D => [1.0, 0.0, 0.0, 1.0, r.f32(0), r.f32(4)],
                    0x402E => [r.f32(0), 0.0, 0.0, r.f32(4), 0.0, 0.0],
                    _ => {
                        let (s, c) = r.f32(0).to_radians().sin_cos();
                        [c, s, -s, c, 0.0, 0.0]
                    }
                };
                self.world = if flags & 0x2000 != 0 {
                    mul(self.world, m)
                } else {
                    mul(m, self.world)
                };
            }
            0x4030 => {
                let k = match flags & 0xFF {
                    3 => self.dpi / 72.0,
                    4 => self.dpi,
                    5 => self.dpi / 300.0,
                    6 => self.dpi / 25.4,
                    _ => 1.0,
                };
                self.unit = (r.f32(0) * k).clamp(1e-6, 1e6);
            }
            _ => {}
        }
    }

    fn keep(&mut self, id: usize, sort: u32, d: &[u8]) {
        let r = Bytes(d);
        let made = match sort {
            1 => Some(Thing::Brush(brush(&r, 0))),
            2 => pen(&r),
            3 => {
                let (n, flags) = (r.u32(4) as usize, r.u32(8));
                let small = flags & 0x4000 != 0;
                // Göreli ve sıkıştırılmış türler okunmaz.
                if flags & 0x1800 != 0 {
                    None
                } else {
                    let all = dots(&r, 12, n, small);
                    let at = 12 + all.len() * if small { 4 } else { 8 };
                    let kinds = d.get(at..).unwrap_or(&[]);
                    Some(Thing::Path(
                        all.into_iter().zip(kinds.iter().copied()).collect(),
                    ))
                }
            }
            5 => picture(&r, self.depth, self.budget),
            6 => {
                let style = r.u32(12);
                let k = match r.u32(8) {
                    3 => self.dpi / 72.0,
                    4 => self.dpi,
                    5 => self.dpi / 300.0,
                    6 => self.dpi / 25.4,
                    _ => 1.0,
                };
                Some(Thing::Font {
                    size: (r.f32(4) * k).abs().clamp(0.1, 5000.0),
                    bold: style & 1 != 0,
                    italic: style & 2 != 0,
                    family: utf16(&r, 24, r.u32(20) as usize),
                })
            }
            7 => Some(Thing::Format(r.u32(12), r.u32(16))),
            _ => None,
        };
        if let Some(t) = self.things.get_mut(id) {
            *t = made;
        }
    }
}

fn utf16(r: &Bytes, at: usize, count: usize) -> String {
    let units: Vec<u16> = (0..count.min(r.0.len() / 2))
        .map(|k| r.u16(at + k * 2) as u16)
        .collect();
    String::from_utf16_lossy(&units)
}

fn pen(r: &Bytes) -> Option<Thing> {
    let flags = r.u32(8);
    let mut at = 20usize;
    let mut dash = false;
    for bit in 0..13 {
        if flags & (1 << bit) == 0 {
            continue;
        }
        at = at.checked_add(match bit {
            0 => 24,
            5 => {
                dash = r.u32(at) != 0;
                4
            }
            8 | 10 => (r.u32(at) as usize).checked_mul(4)?.checked_add(4)?,
            11 | 12 => (r.u32(at) as usize).checked_add(4)?,
            _ => 4,
        })?;
    }
    (at + 12 <= r.0.len()).then(|| Thing::Pen {
        ink: brush(r, at),
        width: r.f32(16).abs().max(0.0),
        dash,
    })
}

/// Resim nesnesi: nokta dizisi, sıkıştırılmış dosya ya da iç içe metafile.
fn picture(r: &Bytes, depth: usize, budget: &Budget) -> Option<Thing> {
    if r.u32(4) == 2 {
        if depth >= MAX_DEPTH {
            return None;
        }
        let size = r.u32(12) as usize;
        let inner = r.0.get(16..16usize.checked_add(size)?)?;
        let svg = super::metafile::nested(inner, depth + 1, budget)?;
        let get = |k: &str| {
            let v = svg.split_once(&format!(" {k}=\""))?.1.split_once('"')?.0;
            v.parse::<f64>().ok()
        };
        return Some(Thing::Image {
            size: (get("width")?, get("height")?),
            href: format!("data:image/svg+xml;base64,{}", base64(svg.as_bytes())),
        });
    }
    let (w, h) = (r.u32(8), r.u32(12));
    let data = r.0.get(28..)?;
    let png = |img: &image::DynamicImage| {
        let mut out = Cursor::new(vec![]);
        img.write_to(&mut out, ImageFormat::Png).ok()?;
        Some(format!("data:image/png;base64,{}", base64(out.get_ref())))
    };
    if r.u32(24) == 1 {
        let mut read = ImageReader::new(Cursor::new(data))
            .with_guessed_format()
            .ok()?;
        read.limits(Limits::default());
        let kind = read.format();
        let img = read.decode().ok()?;
        let size = (f64::from(img.width()), f64::from(img.height()));
        let href = match kind {
            Some(ImageFormat::Jpeg) => {
                let clean = super::strip(data.to_vec());
                format!("data:image/jpeg;base64,{}", base64(&clean))
            }
            _ => png(&img)?,
        };
        return Some(Thing::Image { href, size });
    }
    // Noktaların sırası mavi, yeşil, kırmızı, saydamlık.
    let stride = r.u32(16) as usize;
    let format = r.u32(20);
    let step = match format {
        0x21808 => 3,
        0x22009 | 0x26200A | 0xE200B => 4,
        _ => return None,
    };
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 100_000_000 {
        return None;
    }
    if data.len() < stride.checked_mul(h as usize)? || stride < w as usize * step {
        return None;
    }
    let img = RgbaImage::from_fn(w, h, |x, y| {
        let i = y as usize * stride + x as usize * step;
        let a = if format == 0x26200A || format == 0xE200B {
            data[i + 3]
        } else {
            255
        };
        // Önceden çarpılmış renkler geri bölünür.
        let get = |v: u8| match (format, a) {
            (0xE200B, 1..=254) => (u32::from(v) * 255 / u32::from(a)).min(255) as u8,
            _ => v,
        };
        image::Rgba([get(data[i + 2]), get(data[i + 1]), get(data[i]), a])
    });
    Some(Thing::Image {
        href: png(&image::DynamicImage::ImageRgba8(img))?,
        size: (f64::from(w), f64::from(h)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: u16, flags: u16, data: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        out.extend(kind.to_le_bytes());
        out.extend(flags.to_le_bytes());
        out.extend((data.len() as u32 + 12).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    /// Yalnız EMF+ kaydı taşıyan dosya, 100 × 50 nokta.
    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let mut head = vec![0u8; 88];
        let mut put = |i: usize, v: u32| head[i..i + 4].copy_from_slice(&v.to_le_bytes());
        for (i, v) in [(0, 1), (4, 88), (16, 100), (20, 50), (32, 2646), (36, 1323)] {
            put(i, v);
        }
        for (i, v) in [(72, 1000), (76, 1000), (80, 264), (84, 264)] {
            put(i, v);
        }
        head[40..44].copy_from_slice(b" EMF");
        let all = records.concat();
        head.extend(70u32.to_le_bytes());
        head.extend((all.len() as u32 + 16).to_le_bytes());
        head.extend((all.len() as u32 + 4).to_le_bytes());
        head.extend(b"EMF+");
        head.extend(all);
        head.extend([14, 0, 0, 0, 20, 0, 0, 0]);
        head.extend([0; 12]);
        head
    }

    fn floats(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn words(v: &[u32]) -> Vec<u8> {
        v.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn shapes_follow_the_transforms() {
        let red = [words(&[0x80FF_0000, 1]), floats(&[1.0, 2.0, 3.0, 4.0])].concat();
        let data = file(&[
            record(0x4025, 0, &words(&[7])),
            record(0x402E, 0, &floats(&[2.0, 2.0])),
            record(0x400A, 0x8000, &red),
            record(0x4026, 0, &words(&[7])),
            record(0x400A, 0x8000, &red),
        ]);
        let out = drawing(&data, 0, &Budget::default());
        assert!(out.contains("M2.00 4.00L8.00 4.00L8.00 12.00L2.00 12.00Z"));
        assert!(out.contains("M1.00 2.00L4.00 2.00"));
        assert!(out.contains("fill=\"#ff0000\" fill-opacity=\"0.502\""));
        assert!(super::super::metafile::to_svg(&data, &Budget::default()).is_some());
    }

    #[test]
    fn a_picture_split_over_records_is_put_together() {
        // 2 × 1 nokta: mavi ve yeşil.
        let mut image = words(&[0xDBC0_1002, 1, 2, 1, 8, 0x22009, 0]);
        image.extend([255, 0, 0, 0, 0, 255, 0, 0]);
        let total = image.len() as u32;
        let (a, b) = image.split_at(20);
        let part = |d: &[u8]| [&total.to_le_bytes()[..], d].concat();
        let mut put = words(&[0, 2]);
        put.extend(floats(&[0.0, 0.0, 2.0, 1.0, 10.0, 5.0, 40.0, 20.0]));
        let out = drawing(
            &file(&[
                record(0x4008, 0x8000 | 0x0500 | 3, &part(a)),
                record(0x4008, 0x8000 | 0x0500 | 3, &part(b)),
                record(0x401A, 3, &put),
            ]),
            0,
            &Budget::default(),
        );
        assert!(out.contains("matrix(20.000000 0.000000 0.000000 20.000000 10.000 5.000)"));
        assert!(out.contains("<image width=\"2\" height=\"1\""));
    }

    /// Bir EMF kaydının içindeki yüzlerce küçük kayıt aynı büyük resmi çiziyordu; sınıra ancak kayıt
    /// bitince bakıldığı için yazı gigabaytları buluyordu.
    #[test]
    fn a_picture_drawn_again_and_again_ends_at_the_limit() {
        let mut image = words(&[0xDBC0_1002, 1, 2, 1, 8, 0x22009, 0]);
        image.extend([255, 0, 0, 0, 0, 255, 0, 0]);
        let mut put = words(&[0, 2]);
        put.extend(floats(&[0.0, 0.0, 2.0, 1.0, 10.0, 5.0, 40.0, 20.0]));
        let mut all = record(0x4008, 0x0500 | 3, &image);
        (0..100).for_each(|_| all.extend(record(0x401A, 3, &put)));
        // Dikdörtgenler de tek kayıttadır.
        let boxes = [words(&[0xFF00_00FF, 100]), floats(&[1.0; 400])].concat();
        let budget = Budget::small(5_000, 60_000);
        let count = |records: &[Vec<u8>], what: &str| {
            drawing(&file(records), 0, &budget).matches(what).count()
        };
        assert!((5..50).contains(&count(&[all.clone()], "<image")));
        assert!((5..50).contains(&count(&[record(0x400A, 0x8000, &boxes)], "<path")));
        // Toplam sınır belgenindir: aynı çizimin onuncusu artık alınmaz.
        let data = file(&[all]);
        let mut left = (0..20).map(|_| super::super::metafile::to_svg(&data, &budget).is_some());
        assert!(left.next() == Some(true) && left.last() == Some(false));
    }

    #[test]
    fn nested_metafiles_end() {
        let mut data = file(&[record(0x4008, 0x0500, &words(&[1, 2, 4, 0]))]);
        for _ in 0..200 {
            let mut image = words(&[1, 2, 4, data.len() as u32]);
            image.extend(&data);
            let mut put = words(&[0, 2]);
            put.extend(floats(&[0.0, 0.0, 9.0, 9.0, 0.0, 0.0, 9.0, 9.0]));
            data = file(&[record(0x4008, 0x0500, &image), record(0x401A, 0, &put)]);
        }
        assert!(super::super::metafile::to_svg(&data, &Budget::default()).is_none());
    }

    #[test]
    fn broken_records_end_quietly() {
        let good = file(&[
            record(0x4008, 0x0200, &words(&[1, 0, 0x1FFF, 0, 0, u32::MAX])),
            record(0x4008, 0x0300 | 1, &words(&[1, u32::MAX, 0])),
            record(0x4014, 1, &words(&[0])),
            record(0x401C, 2, &words(&[0, 0, u32::MAX])),
        ]);
        for n in 0..good.len() {
            let _ = drawing(&good[..n], 0, &Budget::default());
        }
    }
}
