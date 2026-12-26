//! DrawingML yazısı (`txBody`): düzeyli stiller, madde imleri, satır aralığı, sığdırma, sütun ve
//! döndürme. Sunumlar, SmartArt ve Excel şekilleri bunu kullanır.
//!
//! Ölçüler PowerPoint'in kendi yazdığı PDF'lerden çıkarıldı (25 sunum, 4.000 satır): satır
//! yüksekliği yazı tipi ne olursa olsun yazı boyunun 1,2 katıdır; yazı tipi yalnız taban çizgisinin
//! bu yükseklikteki yerini belirler. Ayrıntı: [`Painter::edges`].

use std::fmt::Write;

use roxmltree::Node;

use super::color::{color, fill, Fill};
use super::paint::Painter;
use super::shape::{turned, Frame};
use super::{emu, emu_number, percent, symbols};
use crate::docx::math;
use crate::typeset::{invisible, is_rtl, lit, map_font, pt, OWN};
use crate::warning::Warning;
use crate::xml::{kids_of, real, NodeExt};

/// Bir gövdede okunan en çok paragraf.
const MAX_PARAGRAPHS: usize = 20_000;
/// Tek aralıklı satırın yüksekliği, yazı boyunun katı.
pub(super) const LINE: f64 = 1.2;
/// Çizim yazısının ortak ayarları. `pptx`: harf genişlikleri PowerPoint'teki gibi noktanın sekizde
/// birine yuvarlanır (vendor/typst-layout, `shaping.rs`).
pub(crate) const SET: &str =
    "#set par(leading: 0pt, spacing: 0pt, linebreaks: \"simple\", justify: false)
#set text(hyphenate: false, fallback: true, ligatures: false, cjk-latin-spacing: none, features: (\"pptx\",))\n";
/// Sekmeli satır (`tabbed`). Kullanan yazının başına konur: çizim, Word ve Excel sayfasında da durabilir.
const TABS: &str = r##"#let tabs(start, step, stops, left, room, segs) = context {
  // Sonda ayrılmaz bir im durunca yazının sonundaki boşluk da ölçülür.
  let wide(s) = measure[#s\u{2060}].width
  let cur = start
  for (i, s) in segs.enumerate() {
    if i > 0 {
      let hit = stops.find(t => t.at > cur + 0.5pt)
      let stop = if hit != none { hit } else { (at: (calc.floor((cur + 0.5pt) / step) + 1) * step, kind: "left") }
      if stop.kind == "left" and stop.at >= room {
        // Kutunun dışında kalan duraktaki yazı alt satırdan başlar.
        linebreak()
        cur = left
      } else {
        let w = if stop.kind == "left" { 0pt } else { wide(s) }
        if stop.kind == "center" { w = w / 2 }
        let gap = calc.max(0pt, stop.at - cur - w)
        h(gap)
        cur += gap
      }
    }
    s
    if i + 1 < segs.len() { cur += wide(s) }
  }
}
"##;
/// Formülün yazı tipi; Word'de belgenin başında durur, çizimde her formülün yanında.
const MATH: &str = "#show math.equation: set text(font: (\"STIX Two Math\", \"Liberation Serif\", \"DejaVu Sans\"), weight: \"regular\", style: \"normal\", stretch: 100%, tracking: 0pt)\n";
/// Komşusundan ayrılmaz: iki yanında satır bölünmez.
const GLUE: &str = "#\"\\u{2060}\"";
/// Sarmayan yazının genişliği; taşabilecek yazının yüksekliği.
const ENDLESS: f64 = 10_000.0;

/// `other`da yazılı olan alanlar üstüne yazılır.
macro_rules! merge {
    ($a:expr, $b:expr; $($f:ident),+) => { $( if $b.$f.is_some() { $a.$f = $b.$f.clone(); } )+ };
}

/// Satır ya da paragraf aralığı.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Space {
    /// Satır yüksekliğinin katı.
    Times(f64),
    Points(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Bullet {
    None,
    Char(String),
    /// Sayı biçimi ve başlangıç.
    Number(String, i64),
    /// Bellekteki resmin adı.
    Picture(String),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Para {
    pub align: Option<&'static str>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub indent: Option<f64>,
    pub line: Option<Space>,
    pub before: Option<Space>,
    pub after: Option<Space>,
    pub bullet: Option<Bullet>,
    /// İç `None`: yazınınki kullanılır.
    pub bullet_font: Option<Option<String>>,
    pub bullet_size: Option<Option<Space>>,
    pub bullet_paint: Option<Option<String>>,
    pub tabs: Option<Vec<(f64, &'static str)>>,
    pub tab_step: Option<f64>,
    pub rtl: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Run {
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<&'static str>,
    pub strike: Option<u8>,
    pub caps: Option<&'static str>,
    pub paint: Option<Fill>,
    pub outline: Option<Option<String>>,
    pub font: Option<String>,
    /// Çince, Japonca ve Korece harflerin yazı tipi.
    pub asian: Option<String>,
    /// İbranice ve Arapça harflerin yazı tipi.
    pub complex: Option<String>,
    pub symbol: Option<String>,
    pub spacing: Option<f64>,
    /// Bu boydan (punto) başlayarak harf çiftleri sıkıştırılır; 0 = hiç.
    pub kern: Option<f64>,
    /// Üst (artı) ya da alt simge; boyun oranı.
    pub raise: Option<f64>,
    pub mark: Option<String>,
    /// Dil, bölgesiz (`tr`).
    pub lang: Option<String>,
}

impl Para {
    fn over(&mut self, o: &Self) {
        merge!(self, o; align, left, right, indent, line, before, after, bullet, bullet_font,
            bullet_size, bullet_paint, tabs, tab_step, rtl);
    }
}

impl Run {
    pub fn over(&mut self, o: &Self) {
        merge!(self, o; size, bold, italic, underline, strike, caps, paint, outline, font, asian,
            complex, symbol, spacing, kern, raise, mark, lang);
    }
}

/// Dokuz düzeyin stilleri.
#[derive(Clone, Debug, Default)]
pub(crate) struct Levels(pub [(Para, Run); 9]);

impl Levels {
    pub fn over(&mut self, o: &Self) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            a.0.over(&b.0);
            a.1.over(&b.1);
        }
    }

    /// Bütün düzeylere aynı yazı biçimi.
    pub fn run_over(&mut self, r: &Run) {
        self.0.iter_mut().for_each(|l| l.1.over(r));
    }
}

/// Yazının büküldüğü biçim (WordArt) ve ayarları.
#[derive(Clone, Debug)]
pub(crate) struct Warp {
    pub name: String,
    pub adjust: Vec<(String, String)>,
    /// Eski WordArt: yazı, boyu ne olursa olsun şekle sığacak kadar büyür ya da küçülür.
    pub fills: bool,
}

/// `bodyPr`: kutu içi boşluk, dayanak, yön, sığdırma.
#[derive(Clone, Debug, Default)]
pub(crate) struct Body {
    pub insets: [Option<f64>; 4],
    pub anchor: Option<&'static str>,
    /// Yazı bloğu yatayda ortalanır.
    pub centered: Option<bool>,
    pub vert: Option<String>,
    pub wrap: Option<bool>,
    pub columns: Option<usize>,
    pub gap: Option<f64>,
    /// Yazı boyunun oranı ve satır aralığından düşülen pay.
    pub fit: Option<(f64, f64)>,
    pub turn: Option<f64>,
    pub upright: Option<bool>,
    pub warp: Option<Warp>,
    /// İlk paragrafın üst, son paragrafın alt aralığı da sayılır.
    pub ends: Option<bool>,
}

impl Body {
    pub fn read(n: Option<Node>) -> Self {
        let Some(n) = n else { return Self::default() };
        let on = |k: &str| n.attr(k).map(|v| matches!(v, "1" | "true"));
        let fit = n
            .kid("normAutofit")
            .map(|f| {
                let get = |k: &str, d: f64| f.attr(k).and_then(percent).unwrap_or(d);
                (
                    get("fontScale", 1.0).clamp(0.05, 2.0),
                    get("lnSpcReduction", 0.0).clamp(0.0, 0.9),
                )
            })
            .or_else(|| {
                (n.kid("noAutofit").is_some() || n.kid("spAutoFit").is_some()).then_some((1.0, 0.0))
            });
        Body {
            insets: ["lIns", "tIns", "rIns", "bIns"]
                .map(|k| emu(n.attr(k)).map(|v| v.clamp(-500.0, 2000.0))),
            anchor: n.attr("anchor").map(|a| match a {
                "ctr" => "horizon",
                "b" => "bottom",
                _ => "top",
            }),
            centered: on("anchorCtr"),
            vert: n.attr("vert").map(str::to_owned),
            wrap: n.attr("wrap").map(|w| w != "none"),
            columns: n
                .attr("numCol")
                .and_then(|v| v.parse().ok())
                .map(|v: usize| v.clamp(1, 16)),
            gap: emu(n.attr("spcCol")).map(|v| v.clamp(0.0, 1000.0)),
            fit,
            turn: n.attr("rot").and_then(real).map(|r| r / 60_000.0),
            upright: on("upright"),
            ends: on("spcFirstLastPara"),
            warp: n.kid("prstTxWarp").map(|w| Warp {
                name: w.attr("prst").unwrap_or("textNoShape").to_owned(),
                adjust: kids_of(w.kid("avLst"), "gd")
                    .take(16)
                    .filter_map(|g| Some((g.attr("name")?.into(), g.attr("fmla")?.into())))
                    .collect(),
                fills: on("fromWordArt") == Some(true),
            }),
        }
    }

    pub fn over(&mut self, o: &Self) {
        for (a, b) in self.insets.iter_mut().zip(&o.insets) {
            *a = b.or(*a);
        }
        merge!(self, o; anchor, centered, vert, wrap, columns, gap, fit, turn, upright, warp, ends);
    }

    /// Sol, üst, sağ, alt boşluk.
    fn padding(&self) -> [f64; 4] {
        let d = [7.2, 3.6, 7.2, 3.6];
        std::array::from_fn(|i| self.insets[i].unwrap_or(d[i]))
    }
}

/// Otomatik numaralar; düzey başına biçim, başlangıç ve son sayı.
#[derive(Default)]
struct Counter([Option<(String, i64, i64)>; 9]);

impl Counter {
    fn next(&mut self, level: usize, kind: &str, start: i64) -> i64 {
        for deeper in &mut self.0[level + 1..] {
            *deeper = None;
        }
        let n = match &self.0[level] {
            Some((k, s, n)) if k == kind && *s == start => n.saturating_add(1),
            _ => start,
        };
        self.0[level] = Some((kind.to_owned(), start, n));
        n
    }

    /// Numarasız paragraf kendi düzeyindeki ve altındaki saymayı bitirir.
    fn stop(&mut self, level: usize) {
        self.0[level..].iter_mut().for_each(|l| *l = None);
    }
}

/// Paragrafın içindeki parçalar, yazılmadan önce.
pub(super) enum Piece {
    /// Yazı, biçimi ve bağlantısı.
    Text(String, Box<Run>, Option<String>),
    /// Slayt numarası.
    Number(Box<Run>),
    /// Formülün satırları, yazısının biçimi ve tek başına duruyorsa hizası.
    Math(math::Lines, Box<Run>, Option<&'static str>),
    Tab,
    Break(Box<Run>),
}

impl Piece {
    fn run(&self) -> Option<&Run> {
        match self {
            Piece::Text(_, r, _) | Piece::Number(r) | Piece::Math(_, r, _) => Some(r),
            _ => None,
        }
    }
}

/// Yazılmış parça.
enum Part {
    Code(String),
    Tab,
    Break(String),
}

impl Painter<'_, '_> {
    /// `lstStyle`, `titleStyle` gibi düzey listesi.
    pub fn levels(&mut self, n: Option<Node>) -> Levels {
        let mut out = Levels::default();
        let Some(n) = n else { return out };
        if let Some(d) = n.kid("defPPr") {
            let (p, r) = (self.para(d), self.run_style(d.kid("defRPr")));
            for l in &mut out.0 {
                l.0.over(&p);
                l.1.over(&r);
            }
        }
        const NAMES: [&str; 9] = [
            "lvl1pPr", "lvl2pPr", "lvl3pPr", "lvl4pPr", "lvl5pPr", "lvl6pPr", "lvl7pPr", "lvl8pPr",
            "lvl9pPr",
        ];
        for (l, name) in out.0.iter_mut().zip(NAMES) {
            if let Some(k) = n.kid(name) {
                l.0.over(&self.para(k));
                l.1.over(&self.run_style(k.kid("defRPr")));
            }
        }
        out
    }

    fn para(&mut self, n: Node) -> Para {
        let space = |k: &str| {
            let s = n.kid(k)?;
            if let Some(p) = s.kid("spcPct") {
                return Some(Space::Times(
                    p.attr("val").and_then(percent)?.clamp(0.0, 20.0),
                ));
            }
            let v = s.kid("spcPts")?.attr("val").and_then(real)?;
            Some(Space::Points((v / 100.0).clamp(0.0, 2000.0)))
        };
        let length = |k: &str| emu(n.attr(k)).map(|v| v.clamp(-4000.0, 4000.0));
        let mut p = Para {
            align: n.attr("algn").and_then(|a| {
                Some(match a {
                    "l" => "left",
                    "ctr" => "center",
                    "r" => "right",
                    "just" | "justLow" => "justify",
                    "dist" | "thaiDist" => "distribute",
                    _ => return None,
                })
            }),
            left: length("marL"),
            right: length("marR"),
            indent: length("indent"),
            line: space("lnSpc"),
            before: space("spcBef"),
            after: space("spcAft"),
            tabs: n.kid("tabLst").map(|l| {
                l.kids("tab")
                    .take(64)
                    .filter_map(|t| {
                        let kind = match t.attr("algn") {
                            Some("ctr") => "center",
                            Some("r" | "dec") => "right",
                            _ => "left",
                        };
                        Some((emu(t.attr("pos"))?.clamp(0.0, 4000.0), kind))
                    })
                    .collect()
            }),
            tab_step: length("defTabSz").filter(|v| *v > 1.0),
            rtl: n.attr("rtl").map(|v| matches!(v, "1" | "true")),
            ..Default::default()
        };
        for c in n.children().filter(Node::is_element) {
            match c.local() {
                "buNone" => p.bullet = Some(Bullet::None),
                // SmartArt'ta im iki kez yazılıdır ("••"); PowerPoint yalnız ilkini çizer.
                "buChar" => {
                    let sign = c.attr("char").and_then(|c| c.chars().next());
                    p.bullet = sign.map(|c| Bullet::Char(c.into()));
                }
                "buAutoNum" => {
                    let start = c
                        .attr("startAt")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1i64)
                        .clamp(0, 32_767);
                    let kind = c.attr("type").unwrap_or("arabicPeriod");
                    p.bullet = Some(Bullet::Number(kind.to_owned(), start));
                }
                "buBlip" => match self.blip(c) {
                    Some(name) => p.bullet = Some(Bullet::Picture(name)),
                    None => {
                        p.bullet = Some(Bullet::Char("•".into()));
                        p.bullet_font = Some(None);
                    }
                },
                // Tema yazı tipi istense de ("+mj-lt") im yazının kendi yazı tipiyle çizilir (PowerPoint).
                "buFont" => {
                    let own = c.attr("typeface").filter(|f| !f.starts_with('+'));
                    p.bullet_font = Some(own.map(str::to_owned));
                }
                "buFontTx" => p.bullet_font = Some(None),
                "buSzPct" => {
                    p.bullet_size = c
                        .attr("val")
                        .and_then(percent)
                        .map(|v| Some(Space::Times(v.clamp(0.25, 4.0))));
                }
                "buSzPts" => {
                    p.bullet_size = c
                        .attr("val")
                        .and_then(real)
                        .map(|v| Some(Space::Points((v / 100.0).clamp(1.0, 400.0))));
                }
                "buSzTx" => p.bullet_size = Some(None),
                "buClr" => {
                    p.bullet_paint = color(c, self.kit.palette, None).map(|c| Some(c.code()));
                }
                "buClrTx" => p.bullet_paint = Some(None),
                _ => {}
            }
        }
        p
    }

    /// `rPr`, `defRPr`, `endParaRPr`.
    pub fn run_style(&mut self, n: Option<Node>) -> Run {
        let Some(n) = n else { return Run::default() };
        let p = self.kit.palette;
        let on = |k: &str| n.attr(k).map(|v| matches!(v, "1" | "true"));
        let paint = fill(n, p, None);
        let hidden = ["uFill", "uLn"]
            .iter()
            .any(|k| n.kid(k).is_some_and(|f| f.kid("noFill").is_some()));
        let named = |kind: &str| {
            let name = n.kid(kind).and_then(|f| f.attr("typeface"));
            name.filter(|f| !f.is_empty())
        };
        let font = named("latin");
        // Başka biçimlerden çevrilen sunumlar yazı tipini dosya adıyla yazar ("Arial-BoldMT").
        let (font, bold, slanted) = match font.and_then(crate::lookalike::spelled) {
            Some((name, b, i)) => (Some(name), b, i),
            None => (font.map(str::to_owned), false, false),
        };
        Run {
            size: n
                .attr("sz")
                .and_then(real)
                .map(|s| (s / 100.0).clamp(1.0, 4000.0)),
            bold: on("b").filter(|b| *b || !bold).or(bold.then_some(true)),
            italic: on("i")
                .filter(|i| *i || !slanted)
                .or(slanted.then_some(true)),
            // Rengi kapatılmış alt çizgi görünmez; bağlantınınki de.
            underline: hidden.then_some("hidden").or(n.attr("u").map(|u| match u {
                "none" => "",
                "dbl" | "wavyDbl" => "double",
                "heavy" | "dashHeavy" | "dottedHeavy" => "heavy",
                "dotted" | "sysDot" => "dotted",
                "dash" | "dashLong" | "dotDash" | "dotDotDash" => "dashed",
                _ => "single",
            })),
            strike: n.attr("strike").map(|s| match s {
                "sngStrike" => 1,
                "dblStrike" => 2,
                _ => 0,
            }),
            caps: n.attr("cap").map(|c| match c {
                "all" => "all",
                "small" => "small",
                _ => "",
            }),
            paint: (paint != Fill::Unset).then_some(paint),
            outline: n
                .kid("ln")
                .map(|l| super::color::line(Some(l), p, None).map(|s| s.code)),
            font,
            asian: named("ea").map(str::to_owned),
            complex: named("cs").map(str::to_owned),
            symbol: named("sym").map(str::to_owned),
            spacing: n
                .attr("spc")
                .and_then(real)
                .map(|v| (v / 100.0).clamp(-200.0, 400.0)),
            kern: n.attr("kern").and_then(real).map(|v| v / 100.0),
            raise: n.attr("baseline").and_then(percent),
            mark: n
                .kid("highlight")
                .and_then(|h| color(h, p, None))
                .map(|c| c.code()),
            lang: n
                .attr("lang")
                .and_then(|l| l.split('-').next())
                .map(str::to_lowercase),
        }
    }

    /// Taban çizgisinin satır içindeki yeri, yükseklik oranı olarak.
    pub(super) fn share(&mut self, wanted: &str) -> f64 {
        if let Some(m) = self.metrics.get(wanted) {
            return *m;
        }
        let fonts = self.kit.fonts;
        let family = map_font(wanted, fonts).0;
        let m = Some(wanted)
            .filter(|w| !fonts.has(w) && !family.ends_with(OWN))
            .and_then(crate::lookalike::share)
            .or_else(|| fonts.ascent_share(&family))
            .unwrap_or(0.8);
        self.metrics.insert(wanted.to_owned(), m);
        m
    }

    /// Tek aralıklı satırın yüksekliği (boyun katı) ve taban çizgisinin ondaki yeri. SmartArt'ta
    /// satır, PowerPoint'in 1,2 katı değil yazı tipinin kendi yüksekliğindedir.
    fn line_of(&mut self, face: &str) -> (f64, f64) {
        if !self.diagram {
            return (LINE, self.share(face));
        }
        let fonts = self.kit.fonts;
        let family = map_font(face, fonts).0;
        let known = Some(face)
            .filter(|f| !fonts.has(f) && !family.ends_with(OWN))
            .and_then(crate::lookalike::spaced);
        let (up, down) = known.unwrap_or_else(|| {
            let m = fonts.line_metrics(&family);
            (m.ascent, m.descent)
        });
        let full = up + down;
        if (0.5..3.0).contains(&full) {
            (full, up / full)
        } else {
            (LINE, 0.8)
        }
    }

    /// Doğu Asya yazısı olan paragrafta taban çizgisinin yeri. Her yazı tipinin çıkışıyla inişinin
    /// toplamı 1,2 em'e ölçeklenir; satır en büyük çıkışla en büyük inişi alır ve toplam yine 1,2 em'e
    /// ölçeklenir. Tek satırlık paragrafta (`room`: satırın eni) paragraf işaretinin yazı tipi de sayılır.
    fn blended(&mut self, pieces: &[Piece], last: &Run, room: f64) -> Option<f64> {
        let mut faces: Vec<f64> = vec![];
        let (mut east, mut wide) = (false, 0.0);
        for p in pieces {
            let Piece::Text(t, r, _) = p else { continue };
            let (mut han, mut latin) = (0, 0);
            for c in t.chars() {
                if is_asian(c, r.lang.as_deref()) {
                    han += 1;
                } else if !c.is_whitespace() {
                    latin += 1;
                }
            }
            wide += (f64::from(han) + 0.5 * f64::from(latin)) * r.size.unwrap_or(18.0);
            if han > 0 {
                east = true;
                faces.push(self.asian_share(r));
            }
            if latin > 0 {
                let face = self.face(r.font.as_deref());
                faces.push(self.share(&face));
            }
        }
        if !east {
            return None;
        }
        if wide <= room {
            let face = self.face(last.font.as_deref());
            faces.push(self.share(&face));
        }
        let up = faces.iter().copied().fold(0.0, f64::max);
        let down = faces.iter().map(|s| 1.0 - s).fold(0.0, f64::max);
        Some(up / (up + down))
    }

    /// Çince, Japonca ya da Korece harflerin yazı tipinde taban çizgisinin yeri.
    fn asian_share(&self, r: &Run) -> f64 {
        let art = &self.kit.palette.art;
        let wanted = r.asian.as_deref().unwrap_or("+mn-ea");
        let set = if wanted.starts_with("+mj") {
            &art.major
        } else {
            &art.minor
        };
        let language = match r.lang.as_deref() {
            Some("ja") => 1,
            Some("ko") => 2,
            _ => 0,
        };
        let name = art.face(wanted).or(set.east[language].as_deref());
        let name = name.unwrap_or("").to_lowercase();
        let is = |keys: &[&str]| keys.iter().any(|k| name.contains(k));
        // Yazı tiplerinin kendi dosyalarındaki çıkış ve iniş (usWinAscent, usWinDescent).
        let (up, down) = if is(&["yahei", "雅黑"]) {
            (2167.0, 536.0)
        } else if is(&["malgun", "맑은"]) {
            (2229.0, 495.0)
        } else if is(&["meiryo", "メイリオ"]) {
            (2171.0, 901.0)
        } else if is(&["mingliu", "細明"]) {
            (820.0, 204.0)
        } else if is(&["dengxian", "等线"]) {
            (0.8, 0.2)
        } else if is(&["yu gothic", "游ゴシック"]) {
            (0.77, 0.23)
        } else if is(&["biz ud"]) {
            (0.88, 0.12)
        } else {
            // SimSun, SimHei, KaiTi, FangSong, MS Gothic, MS Mincho…
            (220.0, 36.0)
        };
        up / (up + down)
    }

    pub(super) fn face(&self, name: Option<&str>) -> String {
        let art = &self.kit.palette.art;
        name.and_then(|n| art.face(n))
            .or(art.minor.latin.as_deref())
            .unwrap_or("Calibri")
            .to_owned()
    }

    /// İbranice harflerin yazı tipi: serifli ya da serifsiz. Arapça harfler yalnız DejaVu Sans'tadır.
    fn hebrew(&self, r: &Run) -> String {
        const SERIF: [&str; 4] = ["times", "david", "frankruehl", "narkisim"];
        let art = &self.kit.palette.art;
        let wanted = r.complex.as_deref().unwrap_or("+mn-cs");
        let set = if wanted.starts_with("+mj") {
            &art.major
        } else {
            &art.minor
        };
        let name = art.face(wanted).or(set.hebrew.as_deref()).unwrap_or("");
        let lower = name.to_lowercase();
        if map_font(name, self.kit.fonts).0.ends_with(OWN) {
            name.to_owned()
        } else if SERIF.iter().any(|s| lower.starts_with(s)) {
            "Times New Roman".to_owned()
        } else {
            "Arial".to_owned()
        }
    }

    /// Bilgisayardan alınan yazı tipleri, bu yazıda denenecekleri sırayla.
    fn asian(&self, r: &Run) -> impl Iterator<Item = &str> {
        let wanted = r.asian.as_deref().unwrap_or("+mn-ea");
        self.kit.fonts.borrowed(self.kit.palette.art.face(wanted))
    }

    /// Bu biçimin satırda kapladığı yer: taban çizgisinin üstü ve altı. Tek aralıkta yazı tipinin
    /// kendi oranı geçerlidir; daha sıkı aralık satırın üstünden alınır ama alt pay satırın dörtte
    /// birini geçmez; daha geniş aralıkta taban çizgisi satırın dörtte üçündedir. Bir satırda
    /// karışık yazı tipleri satırı büyütmez: oran paragrafın ilk yazısınındır (`baseline`).
    fn edges(&self, r: &Run, line: Space) -> (f64, f64) {
        let full = self.high * r.size.unwrap_or(18.0);
        match line {
            Space::Times(k) if k > 1.0 => (0.75 * k * full, 0.25 * k * full),
            Space::Times(k) => {
                let below = ((1.0 - self.baseline) * full).min(0.25 * k * full);
                (k * full - below, below)
            }
            Space::Points(v) => (v * 0.75, v * 0.25),
        }
    }

    /// `text(…)` çağrısının ayarları.
    fn style(&mut self, r: &Run, (top, bottom): (f64, f64), face: &str) -> String {
        let (family, exact) = if symbols::is_symbol_font(face) {
            ("DejaVu Sans".to_owned(), true)
        } else {
            map_font(face, self.kit.fonts)
        };
        if !exact {
            self.warn.add(Warning::FontSubstituted);
        }
        let full = r.size.unwrap_or(18.0);
        let raise = r.raise.unwrap_or(0.0);
        // Üst ve alt simge üçte iki boydadır.
        let size = if raise == 0.0 { full } else { full * 0.667 };
        // Asıl yazı tipinde olmayan harfler (İbranice, oklar…) önce ona benzeyenden alınır.
        let next = if family.contains("Serif") || family == "Caladea" {
            "Liberation Serif"
        } else {
            "Liberation Sans"
        };
        let more: String = self.asian(r).map(|f| format!(", {}", lit(f))).collect();
        let mut a = format!(
            "font: ({}, \"{next}\", \"DejaVu Sans\"{more}), size: {}, top-edge: {}, bottom-edge: {}",
            lit(&family),
            pt(size),
            pt(top),
            pt(-bottom)
        );
        if raise != 0.0 {
            let _ = write!(a, ", baseline: {}", pt(-raise.clamp(-2.0, 2.0) * full));
        }
        let bold = r.bold == Some(true);
        // Kalını olmayan ailede harfin çevresine, boyunun 1/35'i kalınlıkta çizgi çekilir (PowerPoint).
        let fonts = self.kit.fonts;
        let brought = family.ends_with(OWN) || fonts.borrowed(None).any(|b| b == family);
        let lone = crate::lookalike::lone(face) || brought && !fonts.has_bold(&family);
        let thick = bold && lone;
        if bold && !thick {
            a += ", weight: \"bold\"";
        }
        if r.italic == Some(true) {
            a += ", style: \"italic\"";
        }
        match r.paint.as_ref() {
            _ if self.unseen => a += ", fill: rgb(0, 0, 0, 0)",
            paint if self.listing => {
                let ink = self.legible(paint);
                let _ = write!(a, ", fill: {}", ink.as_deref().unwrap_or("black"));
            }
            Some(Fill::Paint(p)) => {
                let _ = write!(a, ", fill: {p}");
            }
            // İçi boş harf: yalnız çizgisi görünür.
            Some(Fill::None) => a += ", fill: rgb(0, 0, 0, 0)",
            _ => {}
        }
        if let Some(Some(o)) = r.outline.as_ref().filter(|_| !self.unseen) {
            let _ = write!(a, ", stroke: {o}");
        } else if thick && !self.unseen {
            let paint = match &r.paint {
                Some(Fill::Paint(p)) => Some(p.as_str()),
                Some(Fill::None) => None,
                _ => Some("black"),
            };
            if let Some(p) = paint {
                let _ = write!(
                    a,
                    ", stroke: (paint: {p}, thickness: {}, join: \"round\")",
                    pt(size / 35.0)
                );
            }
        }
        let spacing = r.spacing.unwrap_or(0.0);
        if spacing != 0.0 {
            let _ = write!(a, ", tracking: {}", pt(spacing));
        }
        let close = r.kern.is_some_and(|k| k > 0.0 && full >= k) && fonts.kerned(&family);
        if !close && !self.rtl_text {
            a += ", kerning: false";
        }
        let lang = r.lang.as_deref();
        if let Some(l) =
            lang.filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase()))
        {
            let _ = write!(a, ", lang: \"{l}\"");
        }
        a
    }

    /// Yazı parçası → kod. `raw`: yazı yerine geçen Typst ifadesi (slayt numarası).
    fn write_run(&mut self, t: &str, raw: Option<&str>, r: &Run, line: Space) -> String {
        let room = self.edges(r, line);
        self.write_in(t, raw, r, room)
    }

    /// `room`: satırda kapladığı yer (üst, alt).
    fn write_in(&mut self, t: &str, raw: Option<&str>, r: &Run, room: (f64, f64)) -> String {
        let face = self.face(r.font.as_deref());
        let sign = self.face(r.symbol.as_deref().or(r.font.as_deref()));
        let asian = self.asian(r).next().map(str::to_owned);
        let known = self.warn.has(Warning::FontSubstituted);
        let mut out = String::new();
        if let Some(raw) = raw {
            let a = self.style(r, room, &face);
            let _ = write!(out, "#text({a}, {raw})");
        } else {
            let turkish = r.lang.as_deref() == Some("tr");
            let upper = |s: &str| {
                if turkish {
                    s.replace('i', "İ").to_uppercase()
                } else {
                    s.to_uppercase()
                }
            };
            // Simge harfleri, küçük büyük harfler ve Doğu Asya harfleri kendi biçimleriyle ayrı parçadır.
            let special = symbols::is_symbol_font(&face);
            let kind = |c: char, before: Other| {
                let symbol = special || ('\u{f020}'..='\u{f0ff}').contains(&c);
                let small = r.caps == Some("small") && c.is_lowercase();
                let other = match c {
                    _ if symbol => Other::None,
                    '\u{591}'..='\u{5f4}' | '\u{fb1d}'..='\u{fb4f}' => Other::Hebrew,
                    // Sözcüklerin arası da aynı yazı tipindendir.
                    ' ' if before == Other::Hebrew => before,
                    _ if asian.is_some() && is_asian(c, r.lang.as_deref()) => Other::Asian,
                    _ => Other::None,
                };
                (symbol, small, other)
            };
            let mut part = String::new();
            let mut now = (false, false, Other::None);
            let mut parts = vec![];
            for c in t.chars() {
                let k = kind(c, now.2);
                let fit = symbols::fit(&sign, c).filter(|_| k.0 && r.raise.unwrap_or(0.0) == 0.0);
                if (k != now || fit.is_some()) && !part.is_empty() {
                    parts.push((now, std::mem::take(&mut part)));
                }
                now = k;
                if let Some([grow, right, up, tail]) = fit {
                    // Asıl simgenin boyunda, yerinde ve genişliğinde.
                    let size = r.size.unwrap_or(18.0);
                    let mut s = r.clone();
                    s.size = Some(size * grow);
                    let a = self.style(&s, room, "Symbol");
                    parts.push((
                        k,
                        format!(
                            "\0{GLUE}#box[#h({})#text({a}, baseline: {}, {})#h({})]{GLUE}",
                            pt(right * size),
                            pt(-up * size),
                            lit(&symbols::letter(&sign, c).to_string()),
                            pt(tail * size)
                        ),
                    ));
                    continue;
                }
                part.push(if k.0 {
                    symbols::letter(&sign, c)
                } else {
                    symbols::plain(c)
                });
            }
            if !part.is_empty() {
                parts.push((now, part));
            }
            for ((symbol, small, other), text) in parts {
                if let Some(code) = text.strip_prefix('\0') {
                    out += code;
                    continue;
                }
                self.cover(&text);
                let text = if small || r.caps == Some("all") {
                    upper(&text)
                } else {
                    text
                };
                let own = match other {
                    Other::Asian => asian.clone(),
                    Other::Hebrew => Some(self.hebrew(r)),
                    Other::None => None,
                };
                let face = match &own {
                    _ if symbol => "Symbol",
                    Some(own) => own,
                    None => &face,
                };
                let a = if small {
                    let mut s = r.clone();
                    s.size = r.size.map(|s| s * 0.8);
                    self.style(&s, room, face)
                } else {
                    self.style(r, room, face)
                };
                let _ = write!(out, "#text({a}, {})", lit(&text));
            }
            if invisible(t) {
                self.warn.unseen_font(known);
            }
        }
        if self.unseen {
            return out;
        }
        if let Some(m) = &r.mark {
            out = format!("#highlight(fill: {m}, extent: 0pt)[{out}]");
        }
        let size = r.size.unwrap_or(18.0);
        match r.underline.unwrap_or("") {
            "" | "hidden" => {}
            "double" => {
                let w = size * 0.05;
                out = format!(
                    "#underline(evade: false, offset: {}, stroke: {})[#underline(evade: false, offset: {}, stroke: {})[{out}]]",
                    pt(size * 0.17), pt(w), pt(size * 0.08), pt(w)
                );
            }
            kind => {
                let width = if kind == "heavy" { 0.11 } else { 0.06 };
                let dash = match kind {
                    "dotted" | "dashed" => format!(", dash: \"{kind}\""),
                    _ => String::new(),
                };
                out = format!(
                    "#underline(evade: false, stroke: (thickness: {}{dash}))[{out}]",
                    pt(size * width)
                );
            }
        }
        match r.strike.unwrap_or(0) {
            0 => {}
            1 => out = format!("#strike[{out}]"),
            _ => {
                out = format!(
                    "#strike(offset: {})[#strike(offset: {})[{out}]]",
                    pt(size * -0.3),
                    pt(size * -0.2)
                )
            }
        }
        out
    }

    /// Gömülü yazı tiplerinin hiçbirinde olmayan harf bildirilir (Çince, Japonca, Korece…).
    fn cover(&mut self, text: &str) {
        if text.chars().any(|c| {
            c as u32 > 0x24F && !c.is_whitespace() && !c.is_control() && !self.kit.fonts.covers(c)
        }) {
            self.warn.add(Warning::MissingLetters);
        }
    }

    /// Yazının tamamı, üst üste paragraflar. İkinci değer: içinde görünen bir şey var mı.
    /// `ends`: ilk ve son paragrafın dış aralıkları da sayılır.
    pub fn paragraphs(
        &mut self,
        t: Node,
        base: &Levels,
        fit: (f64, f64),
        width: f64,
        heading: bool,
        ends: bool,
    ) -> (String, bool) {
        let mut own = base.clone();
        own.over(&self.levels(t.kid("lstStyle")));
        self.tallest = 1.0;
        self.even = None;
        let mut even = true;
        let mut out = String::new();
        let mut any = false;
        let mut counter = Counter::default();
        let mut after = 0.0;
        if t.kids("p").nth(MAX_PARAGRAPHS).is_some() {
            self.warn.add(Warning::Shape);
        }
        for (i, p) in t.kids("p").take(MAX_PARAGRAPHS).enumerate() {
            let (para, run) = self.style_of(p, &own, fit.0);
            let level = level_of(p);
            let done = self.paragraph(p, &para, &run, fit, level, &mut counter, width, heading);
            any |= done.seen;
            let gap = after + if i == 0 && !ends { 0.0 } else { done.before };
            even &= gap == 0.0 && done.line.is_some() && (i == 0 || self.even == done.line);
            self.even = done.line;
            if gap > 0.0 {
                let _ = write!(out, "#v({})", pt(gap));
            }
            out += &done.code;
            after = done.after;
        }
        if ends && after > 0.0 {
            let _ = write!(out, "#v({})", pt(after));
            even = false;
        }
        self.even = self.even.filter(|_| even);
        if out.contains("#tabs(") {
            out.insert_str(0, TABS);
        }
        (out, any)
    }

    /// Paragrafın biçimi ve yazılarının temel biçimi; `k`: sığdırma oranı.
    pub(super) fn style_of(&mut self, p: Node, own: &Levels, k: f64) -> (Para, Run) {
        let (mut para, mut run) = own.0[level_of(p)].clone();
        if let Some(n) = p.kid("pPr") {
            para.over(&self.para(n));
            // Sunum üreten programlar paragrafın bütününe verilen biçimi buraya yazar.
            run.over(&self.run_style(n.kid("defRPr")));
        }
        scale(&mut run, k);
        (para, run)
    }

    #[allow(clippy::too_many_arguments)]
    fn paragraph(
        &mut self,
        p: Node,
        para: &Para,
        base: &Run,
        fit: (f64, f64),
        level: usize,
        counter: &mut Counter,
        width: f64,
        heading: bool,
    ) -> Done {
        let line = match para.line.unwrap_or(Space::Times(1.0)) {
            Space::Times(k) => Space::Times((k - fit.1).max(0.1)),
            Space::Points(v) => Space::Points(v.max(0.5)),
        };
        self.rtl_text = para.rtl == Some(true)
            || p.descendants()
                .filter(|t| t.is_text())
                .filter_map(|t| t.text())
                .flat_map(str::chars)
                .any(is_rtl);
        let mut pieces = vec![];
        self.inline(p, base, fit.0, &mut pieces, 0);
        let mut last = base.clone();
        let mut end = self.run_style(p.kid("endParaRPr"));
        end.size = end.size.map(|s| fitted(s, fit.0));
        last.over(&end);
        // Boş satırın vurgusu ve çizgisi görünmez.
        (last.mark, last.underline, last.strike) = (None, None, None);
        let blank = pieces.is_empty();
        let shown = match pieces.as_slice() {
            [Piece::Math(_, _, at)] => *at,
            _ => None,
        };
        let first = pieces.iter().find_map(Piece::run).cloned();
        let tallest = pieces
            .iter()
            .filter_map(Piece::run)
            .map(|r| r.size.unwrap_or(18.0))
            .fold(0.0, f64::max);
        let tallest = if tallest > 0.0 {
            tallest
        } else {
            last.size.unwrap_or(18.0)
        };
        let same = pieces
            .iter()
            .filter_map(Piece::run)
            .all(|r| r.size.unwrap_or(18.0) == tallest);
        let face = self.face(first.as_ref().unwrap_or(&last).font.as_deref());
        (self.high, self.baseline) = self.line_of(&face);
        if !self.diagram {
            let room = width - para.left.unwrap_or(0.0) - para.right.unwrap_or(0.0);
            if let Some(share) = self.blended(&pieces, &last, room) {
                self.baseline = share;
            }
        }
        // Son satır boşsa da yer tutar; boş satır, paragraf işaretinin boyundadır.
        let open = matches!(pieces.last(), Some(Piece::Break(_))) || first.is_none();
        let number = self.number.clone();
        let mut spaced = false;
        let mut parts: Vec<Part> = pieces
            .into_iter()
            .map(|p| match p {
                Piece::Text(t, r, to) => {
                    spaced = t.ends_with(' ');
                    let code = self.write_run(&t, None, &r, line);
                    Part::Code(match to {
                        Some(to) => format!("#link({to})[{code}]"),
                        None => code,
                    })
                }
                Piece::Number(r) => Part::Code(self.write_run("", Some(&number), &r, line)),
                Piece::Math(rows, r, _) => {
                    spaced = false;
                    Part::Code(self.equation(&rows, &r, line))
                }
                Piece::Tab => Part::Tab,
                // Satır sonundaki boşluklar sığmasa da taşar; arkalarına im konursa alta kayarlar.
                Piece::Break(_) if std::mem::take(&mut spaced) => {
                    Part::Break("#linebreak()".into())
                }
                Piece::Break(r) => {
                    let blank = self.write_run("\u{200b}", None, &r, line);
                    Part::Break(format!("{blank}#linebreak()"))
                }
            })
            .collect();
        if open {
            // Eni olmayan paragrafın boyunu motor sarmayan kutuda sıfır sayar.
            let blank = if first.is_none() {
                "\u{a0}"
            } else {
                "\u{200b}"
            };
            parts.push(Part::Code(self.write_run(blank, None, &last, line)));
        }

        let (mut left, mut right) = (para.left.unwrap_or(0.0), para.right.unwrap_or(0.0));
        let hang = para.indent.unwrap_or(0.0);
        let indent = hang.max(-left.max(0.0));
        let rtl = para.rtl == Some(true);
        if rtl {
            std::mem::swap(&mut left, &mut right);
        }
        let mut inner = String::new();
        let mark = if blank {
            None
        } else {
            self.bullet(para, first.as_ref().unwrap_or(base), line, level, counter)
        };
        if blank && !matches!(para.bullet, Some(Bullet::Number(..))) {
            counter.stop(level);
        }
        if indent != 0.0 {
            let _ = write!(inner, "#h({})", pt(indent));
        }
        let mut start = left.max(0.0) + indent;
        if let Some((code, wide)) = mark {
            // İm kutunun kenarına dayansa da yazı, asılı girinti kadar sonra başlar; girintiye sığmayan
            // im yazıyı iter.
            let w = (-hang).max(wide);
            // Madde iminin iki yanında satır bölünmez: sığmayan uzun sözcük de imin yanından başlar.
            // İçteki kutu biraz geniştir: yuvarlanan genişlikler imi ikinci satıra düşürmesin.
            let _ = write!(
                inner,
                "{GLUE}#box(width: {})[#box(width: {})[{code}]]{GLUE}",
                pt(w),
                pt(w + 1.0)
            );
            start += w;
        }
        if parts.iter().any(|p| matches!(p, Part::Tab)) {
            inner += &tabbed(parts, para, start, left, width - right);
        } else {
            for p in parts {
                if let Part::Code(c) | Part::Break(c) = p {
                    inner += &c;
                }
            }
        }
        if heading && !blank {
            inner = format!("#heading(level: 1, numbering: none, outlined: true)[{inner}]");
        }
        let align = match shown.or(para.align) {
            Some(a @ ("center" | "right" | "left")) => a,
            _ if rtl => "right",
            _ => "left",
        };
        // Yön dilden değil paragraftan gelir: İbranice yazı da soldan sağa paragrafta durabilir.
        let dir = if rtl { "rtl" } else { "ltr" };
        let mut set = format!("#set align({align})\n#set text(dir: {dir})");
        if matches!(para.align, Some("justify" | "distribute")) {
            set += "\n#set par(justify: true)";
        }
        if left != 0.0 || right != 0.0 {
            // Girintiler yazıya yer bırakmıyorsa sağdaki yok sayılır.
            if left + right > width - 6.0 {
                right = 0.0;
            }
            inner = format!("#pad(left: {}, right: {})[{inner}]", pt(left), pt(right));
        }
        let wide = if width >= ENDLESS { "auto" } else { "100%" };
        let code = format!(
            "#block(width: {wide}, above: 0pt, below: 0pt, breakable: false)[{set}\n{inner}]"
        );
        let height = self.high * tallest.max(1.0);
        self.tallest = self.tallest.max(tallest);
        let gap = |s: Option<Space>| match s {
            Some(Space::Times(k)) => k * height,
            // Puntoyla yazılan aralık sığdırmada küçülmez.
            Some(Space::Points(v)) => v,
            None => 0.0,
        };
        Done {
            code,
            before: gap(para.before),
            after: gap(para.after),
            seen: !blank,
            line: same.then_some(match line {
                Space::Times(k) => k * height,
                Space::Points(v) => v,
            }),
        }
    }

    /// `k`: sığdırma oranı.
    pub(super) fn inline(
        &mut self,
        p: Node,
        base: &Run,
        k: f64,
        out: &mut Vec<Piece>,
        depth: usize,
    ) {
        if depth > 8 {
            return;
        }
        for n in p.children().filter(Node::is_element) {
            let mut r = base.clone();
            let props = n.kid("rPr");
            let mut own = self.run_style(props);
            own.size = own.size.map(|s| fitted(s, k));
            r.over(&own);
            match n.local() {
                "fld" if n.attr("type") == Some("slidenum") => out.push(Piece::Number(Box::new(r))),
                "r" | "fld" => {
                    let link = props.and_then(|p| p.kid("hlinkClick")).filter(|l| {
                        ["id", "action"]
                            .iter()
                            .any(|k| l.attr(k).is_some_and(|v| !v.is_empty()))
                    });
                    let target = link.and_then(|l| self.target(l));
                    // Bir yere götürmese de (dosya, gizli slayt, "eylem yok") bağlantı gibi görünür.
                    if link.is_some() {
                        self.link_style(&mut r, link);
                    }
                    let text = n.kid("t").and_then(|t| t.text()).unwrap_or("");
                    let today = self.now.and_then(|now| {
                        let lang = props.and_then(|p| p.attr("lang")).unwrap_or("");
                        super::date::renew(n.attr("type")?, text, lang, now)
                    });
                    let text = today.as_deref().unwrap_or(text);
                    let mut part = String::new();
                    for c in text.chars().map(Some).chain([None]) {
                        match c {
                            Some('\r') => {}
                            // Yazının içindeki satır sonu yeni satırdır.
                            Some(c) if !matches!(c, '\t' | '\u{b}' | '\n') => part.push(c),
                            mark => {
                                let t = std::mem::take(&mut part);
                                match out.last_mut() {
                                    _ if t.is_empty() => {}
                                    // Yazım denetiminin böldüğü parçalar tek yazıdır.
                                    Some(Piece::Text(p, s, to)) if **s == r && *to == target => {
                                        p.push_str(&t);
                                    }
                                    _ => out.push(Piece::Text(
                                        t,
                                        Box::new(r.clone()),
                                        target.clone(),
                                    )),
                                }
                                match mark {
                                    Some('\t') => out.push(Piece::Tab),
                                    Some(_) => out.push(Piece::Break(Box::new(r.clone()))),
                                    None => {}
                                }
                            }
                        }
                    }
                }
                "br" => out.push(Piece::Break(Box::new(r))),
                "AlternateContent" => {
                    if let Some(x) = n.kid("Choice").or_else(|| n.kid("Fallback")) {
                        self.inline(x, base, k, out, depth + 1);
                    }
                }
                "m" => self.inline(n, base, k, out, depth + 1),
                "oMath" | "oMathPara" => out.extend(self.maths(n, p, base, k)),
                _ => {}
            }
        }
    }

    /// Formül (`m:oMath`, `m:oMathPara`); `p`: içinde durduğu öğe.
    fn maths(&mut self, n: Node, p: Node, base: &Run, k: f64) -> Option<Piece> {
        let shown = n.local() == "oMathPara" && alone(p);
        let mut r = base.clone();
        let mut own = self.run_style(math::first_format(n));
        own.size = own.size.map(|s| fitted(s, k));
        r.over(&own);
        // Kalın ve eğik harfler formülde ayrı harflerdir; öteki süsler formülde yoktur.
        r = Run {
            size: r.size,
            paint: r.paint,
            lang: r.lang,
            ..Default::default()
        };
        let mut host = Sum {
            base,
            whole: &r,
            k,
            p: self,
        };
        let rows = math::lines(&mut host, n, shown, (false, shown));
        let align = || {
            let own = n.kid("oMathParaPr").and_then(|p| p.val("jc"));
            match own {
                Some("left") => "left",
                Some("right") => "right",
                _ => "center",
            }
        };
        let seen = rows.iter().any(|r| r.0.is_some());
        seen.then(|| Piece::Math(rows, Box::new(r), shown.then(align)))
    }

    /// Formülün satırları, paragrafın satır yüksekliğiyle.
    fn equation(&mut self, rows: &math::Lines, r: &Run, line: Space) -> String {
        let room = self.edges(r, line);
        let face = self.face(None);
        let a = self.style(r, room, &face);
        let put = |code: &str| format!("#text({a})[{MATH}{code}]");
        let rows: Vec<String> = rows
            .iter()
            .map(|row| match row {
                (Some(l), Some(n)) => format!("#h(1fr){}#h(1fr){}", put(l), put(n)),
                (Some(l), None) => put(l),
                _ => String::new(),
            })
            .collect();
        rows.join("#linebreak()")
    }

    /// Bağlantı temanın bağlantı renginde ve altı çizilidir.
    fn link_style(&mut self, r: &mut Run, link: Option<Node>) {
        // Yeni sürümler "yazının rengini koru" ayarını uzantıda tutar.
        let keep = link
            .and_then(|l| l.find("hlinkClr"))
            .is_some_and(|c| c.attr("val") == Some("tx"));
        if !keep {
            let p = self.kit.palette;
            if let Some(c) = p.theme.get(p.map[10]).and_then(|c| crate::typeset::rgb(c)) {
                r.paint = Some(Fill::Paint(c));
            }
        }
        if r.underline.unwrap_or("").is_empty() {
            r.underline = Some("single");
        }
    }

    /// Madde imi ve genişliği.
    fn bullet(
        &mut self,
        para: &Para,
        text: &Run,
        line: Space,
        level: usize,
        counter: &mut Counter,
    ) -> Option<(String, f64)> {
        let bullet = para.bullet.clone().unwrap_or(Bullet::None);
        if !matches!(bullet, Bullet::Number(..)) {
            counter.stop(level);
        }
        let mut r = Run {
            size: text.size,
            bold: text.bold,
            italic: text.italic,
            paint: text.paint.clone(),
            font: text.font.clone(),
            lang: text.lang.clone(),
            ..Default::default()
        };
        // Üst katmandan gelen simge yazı tipi numaraya uygulanmaz.
        let number = matches!(bullet, Bullet::Number(..));
        if let Some(Some(f)) = &para.bullet_font {
            if !(number && symbols::is_symbol_font(f)) {
                r.font = Some(f.clone());
            }
        }
        if let Some(Some(c)) = &para.bullet_paint {
            r.paint = Some(Fill::Paint(c.clone()));
        }
        let full = text.size.unwrap_or(18.0);
        let size = match para.bullet_size {
            Some(Some(Space::Times(k))) => full * k,
            Some(Some(Space::Points(v))) => v,
            _ => full,
        };
        r.size = Some(size);
        let words = match bullet {
            Bullet::None => return None,
            Bullet::Char(c) => c,
            Bullet::Number(kind, start) => {
                let n = counter.next(level, &kind, start);
                numbered(n, &kind)
            }
            Bullet::Picture(name) => {
                let (w, h) = super::image_size(self.images, &name).unwrap_or((1.0, 1.0));
                let tall = size * 0.8;
                let wide = (tall * w / h.max(1.0)).min(tall * 4.0);
                let code = format!(
                    "#box(height: 0pt, place(bottom + left, image(\"{name}\", width: {}, height: {})))",
                    pt(wide),
                    pt(tall)
                );
                return Some((code, wide));
            }
        };
        if words.is_empty() {
            return None;
        }
        let face = self.face(r.font.as_deref());
        let (family, _) = if symbols::is_symbol_font(&face) {
            ("DejaVu Sans".to_owned(), true)
        } else {
            map_font(&face, self.kit.fonts)
        };
        let shown: String = words
            .chars()
            .map(|c| {
                if symbols::is_symbol_font(&face) || ('\u{f020}'..='\u{f0ff}').contains(&c) {
                    symbols::letter(&face, c)
                } else {
                    c
                }
            })
            .collect();
        let mut wide = self.kit.fonts.width(&family, r.bold == Some(true), &shown) * size;
        r.underline = None;
        // İm satırı yükseltmez: yer hesabı yazınınkidir.
        let room = self.edges(text, line);
        let code = self.write_in(&words, None, &r, room);
        let mut one = words.chars();
        if let (Some(c), None) = (one.next(), one.next()) {
            if let Some([grow, right, _, tail]) = symbols::fit(&face, c) {
                wide = wide * grow + (right + tail) * size;
            }
        }
        Some((code, wide))
    }

    /// Yazıyı şeklin içindeki yerine koyar. `area`: yazı alanının kenarları, şeklin köşesinden.
    pub fn body(
        &mut self,
        t: Node,
        levels: &Levels,
        body: &Body,
        area: [f64; 4],
        f: Frame,
        heading: bool,
    ) -> Option<String> {
        let [l, top, r, b] = body.padding();
        let (mut x0, mut x1) = (area[0] + l, area[2] - r);
        let (mut y0, mut y1) = (area[1] + top, area[3] - b);
        let anchor = body.anchor.unwrap_or("top");
        // Boşluklar kutudan büyükse fazlası iki yandan eşit düşülür; yazı ortada kalan çizgidedir.
        for (from, to, least) in [(&mut x0, &mut x1, 1.0), (&mut y0, &mut y1, 0.0)] {
            if *to - *from < least {
                let mid = (*from + *to) / 2.0;
                (*from, *to) = (mid - least / 2.0, mid + least / 2.0);
            }
        }
        let fit = body.fit.unwrap_or((1.0, 0.0));
        if body.warp.as_ref().is_some_and(|w| w.name != "textNoShape") {
            // Eğriler şeklin bütününe göredir, kutu içi boşluklar sayılmaz.
            if let Some(code) = self.warped(t, levels, body, area, fit) {
                // Asıl yazı saydam olarak kalır.
                self.unseen = true;
                let flat = Body {
                    warp: None,
                    ..body.clone()
                };
                let under = self.body(t, levels, &flat, area, f, heading);
                self.unseen = false;
                return Some(under.unwrap_or_default() + &code);
            }
            self.warn.add(Warning::Shape);
        }
        let upright = body.upright == Some(true);
        if upright && (45.0..135.0).contains(&f.turn.rem_euclid(180.0)) {
            // Yan yatmış şekilde dik duran yazının alanı da yan yatar.
            let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let (hw, hh) = ((y1 - y0) / 2.0, (x1 - x0) / 2.0);
            (x0, x1, y0, y1) = (cx - hw, cx + hw, cy - hh, cy + hh);
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let vert = body.vert.as_deref().unwrap_or("horz");
        let stacked = vert.starts_with("wordArtVert");
        let mut turn = match vert {
            "vert270" => -90.0,
            "vert" | "eaVert" | "mongolianVert" => 90.0,
            _ => 0.0,
        };
        let side = turn != 0.0;
        let (bw, bh) = if side { (h, w) } else { (w, h) };
        turn += body.turn.unwrap_or(0.0);
        if upright {
            turn -= f.turn;
        }
        if f.flip.1 {
            turn += 180.0;
        }
        let wrap = body.wrap != Some(false);
        let columns = body.columns.unwrap_or(1);
        let gap = body.gap.unwrap_or(0.0);
        let width = if !wrap || stacked {
            ENDLESS
        } else {
            ((bw - gap * (columns as f64 - 1.0)) / columns as f64).max(1.0)
        };
        let (code, any) = if stacked {
            self.stack(t, levels, fit, vert == "wordArtVertRtl")
        } else {
            let ends = body.ends == Some(true);
            self.paragraphs(t, levels, fit, width, heading, ends)
        };
        if !any {
            return None;
        }
        let centered = body.centered == Some(true);
        let inner = if columns > 1 && wrap {
            let code = code.replace("0pt, breakable: false)[#set align", "0pt)[#set align");
            // Sütunlar kutunun boyundadır; yazı sığmıyorsa eşit dolacak kadar uzarlar. Satırları eşit
            // yazının sığıp sığmadığı satır sayısından bellidir, ötekinde bir satırlık pay bırakılır.
            let room = self.even.filter(|h| *h > 0.0).map_or(
                bh * columns as f64 - self.high * self.tallest * (columns as f64 - 1.0),
                |h| ((bh + 0.01) / h).floor() * h * columns as f64 + 0.01,
            );
            format!(
                "context {{ let body = [{SET}#set text(costs: (orphan: 0%, widow: 0%))\n{code}]; let all = measure(block(width: {}, body)).height; let need = if all <= {} {{ 0pt }} else {{ all / {columns} + {} }}; block(width: {}, height: calc.max(need, {}), columns({columns}, gutter: {}, body)) }}",
                pt(width), pt(room), pt(self.high * self.tallest), pt(bw), pt(bh), pt(gap)
            )
        } else {
            // Satıra bölünmeyen yazı kutunun iki yanından eşit taşar.
            let side = if centered {
                "center"
            } else if width >= ENDLESS {
                self.lead_side(t, levels)
            } else {
                "left"
            };
            let (wide, dx, code) = if width >= ENDLESS {
                let dx = match side {
                    "center" => (bw - ENDLESS) / 2.0,
                    "right" => bw - ENDLESS,
                    _ => 0.0,
                };
                (ENDLESS, dx, format!("block(width: auto)[{SET}{code}]"))
            } else if centered {
                let code = code.replace("#block(width: 100%, above", "#block(width: auto, above");
                (bw, 0.0, format!("block(width: auto)[{SET}{code}]"))
            } else {
                (bw, 0.0, format!("block(width: {})[{SET}{code}]", pt(bw)))
            };
            // Yer, yazının dayandığı kenardan uzağa doğru sınırsızdır: motor sığmayan satırları
            // dar yerde üst üste koyar.
            let dy = match anchor {
                "horizon" => (bh - ENDLESS) / 2.0,
                "bottom" => bh - ENDLESS,
                _ => 0.0,
            };
            format!(
                "place(top + left, dx: {}, dy: {}, box(width: {}, height: {}, place({side} + {anchor}, {code})))",
                pt(dx), pt(dy), pt(wide), pt(ENDLESS)
            )
        };
        let inner = format!("block(width: {}, height: {}, {inner})", pt(bw), pt(bh));
        let inner = if turn.rem_euclid(360.0) == 0.0 {
            inner
        } else {
            turned(turn, bw, bh, &inner)
        };
        // Döndürülen kutu yazı alanının ortasında kalır.
        Some(format!(
            "#place(top + left, dx: {}, dy: {}, {inner})",
            pt((x0 + x1 - bw) / 2.0),
            pt((y0 + y1 - bh) / 2.0)
        ))
    }

    /// Sarmayan yazının bağlandığı yan: ilk paragrafınki.
    fn lead_side(&mut self, t: Node, levels: &Levels) -> &'static str {
        let mut own = levels.clone();
        own.over(&self.levels(t.kid("lstStyle")));
        let p = t.kid("p").and_then(|p| p.kid("pPr"));
        let level = p
            .and_then(|p| p.attr("lvl")?.parse::<usize>().ok())
            .unwrap_or(0)
            .min(8);
        let mut para = own.0[level].0.clone();
        if let Some(n) = p {
            para.over(&self.para(n));
        }
        match para.align {
            Some(a @ ("center" | "right")) => a,
            _ => "left",
        }
    }

    /// Harfleri alt alta duran yazı; her satır ayrı sütundur.
    fn stack(&mut self, t: Node, levels: &Levels, fit: (f64, f64), rtl: bool) -> (String, bool) {
        const MOST: usize = 2_000;
        let mut own = levels.clone();
        own.over(&self.levels(t.kid("lstStyle")));
        let line = Space::Times(1.0);
        let mut columns = vec![];
        let mut left = MOST;
        for p in t.kids("p") {
            let (_, run) = self.style_of(p, &own, fit.0);
            let mut pieces = vec![];
            self.inline(p, &run, fit.0, &mut pieces, 0);
            let mut letters: Vec<String> = vec![];
            for piece in pieces {
                match piece {
                    Piece::Text(t, r, _) => {
                        let mut all: Vec<String> = vec![];
                        for c in t.chars() {
                            // Aksan, harfinin üstünde kalır.
                            match all.last_mut() {
                                Some(l) if ('\u{300}'..='\u{36f}').contains(&c) => l.push(c),
                                _ => all.push(c.into()),
                            }
                        }
                        if all.len() > left {
                            self.warn.add(Warning::Shape);
                            all.truncate(left);
                        }
                        left -= all.len();
                        letters.extend(all.iter().map(|l| self.write_run(l, None, &r, line)));
                    }
                    Piece::Number(r) => {
                        let number = self.number.clone();
                        letters.push(self.write_run("", Some(&number), &r, line));
                    }
                    Piece::Math(rows, r, _) => letters.push(self.equation(&rows, &r, line)),
                    Piece::Tab => {}
                    Piece::Break(_) => columns.push(std::mem::take(&mut letters)),
                }
            }
            columns.push(letters);
        }
        let any = columns.iter().any(|c| !c.is_empty());
        if rtl {
            columns.reverse();
        }
        let cells: Vec<String> = columns
            .iter()
            .map(|c| format!("[#set align(center)\n{}]", c.join("#linebreak()")))
            .collect();
        (
            format!(
                "#grid(columns: {}, column-gutter: 2pt, {})",
                cells.len().max(1),
                cells.join(", ")
            ),
            any,
        )
    }
}

/// Latin yazı tipinden alınmayan harfler.
#[derive(Clone, Copy, PartialEq)]
enum Other {
    None,
    Asian,
    Hebrew,
}

/// Çince, Japonca ve Korece yazının harfi mi; tırnak gibi ortak noktalama yazının diline bakar.
fn is_asian(c: char, lang: Option<&str>) -> bool {
    match c {
        '\u{b7}' | '\u{2014}' | '\u{2018}'..='\u{201d}' | '\u{2026}' => {
            matches!(lang, Some("zh" | "ja" | "ko"))
        }
        '\u{1100}'..='\u{11ff}'
        | '\u{2e80}'..='\u{a4cf}'
        | '\u{a960}'..='\u{a97f}'
        | '\u{ac00}'..='\u{d7ff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff00}'..='\u{ffef}'
        | '\u{20000}'..='\u{3ffff}' => true,
        _ => false,
    }
}

struct Done {
    code: String,
    before: f64,
    after: f64,
    seen: bool,
    /// Satırların yüksekliği, hepsinde aynıysa.
    line: Option<f64>,
}

fn level_of(p: Node) -> usize {
    p.kid("pPr")
        .and_then(|p| p.attr("lvl")?.parse::<usize>().ok())
        .unwrap_or(0)
        .min(8)
}

/// Sığdırılan yazının boyu tam puntoya yuvarlanır.
fn fitted(size: f64, k: f64) -> f64 {
    if k == 1.0 {
        size
    } else {
        (size * k).round().max(1.0)
    }
}

fn scale(r: &mut Run, k: f64) {
    if k != 1.0 {
        r.size = Some(fitted(r.size.unwrap_or(18.0), k));
    }
}

/// Sekmeli satır (`TABS`); duraklar yazı alanının kenarından ölçülür. `room`: yazı alanının sağı.
fn tabbed(parts: Vec<Part>, para: &Para, start: f64, left: f64, room: f64) -> String {
    let mut stops: Vec<(f64, &str)> = para.tabs.clone().unwrap_or_default();
    if para.indent.is_some_and(|i| i < 0.0) {
        // Asılı girinti kendi başına bir duraktır.
        stops.push((left, "left"));
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let list: String = stops
        .iter()
        .map(|(at, kind)| format!("(at: {}, kind: \"{kind}\", lead: none),", pt(*at)))
        .collect();
    let step = para.tab_step.unwrap_or(72.0).max(3.0);
    let mut out = String::new();
    let mut segs = vec![String::new()];
    let mut from = start;
    let close = |segs: &mut Vec<String>, from: f64, out: &mut String| {
        let all = std::mem::replace(segs, vec![String::new()]);
        if all.len() == 1 {
            out.push_str(&all[0]);
            return;
        }
        let list_of: String = all.iter().map(|s| format!("[{s}],")).collect();
        let _ = write!(
            out,
            "#tabs({}, {}, ({list}), {}, {}, ({list_of}))",
            pt(from),
            pt(step),
            pt(left),
            pt(room)
        );
    };
    for p in parts {
        match p {
            Part::Code(c) => segs.last_mut().expect("en az bir dilim").push_str(&c),
            Part::Tab => segs.push(String::new()),
            Part::Break(c) => {
                segs.last_mut().expect("en az bir dilim").push_str(&c);
                close(&mut segs, from, &mut out);
                from = left;
            }
        }
    }
    close(&mut segs, from, &mut out);
    out
}

/// Çizim yazısındaki formül; parçaları yazının biçiminden ve kendi yazdıklarından alır.
struct Sum<'m, 'a: 'w, 'w> {
    p: &'m mut Painter<'a, 'w>,
    base: &'m Run,
    /// Formülün bütününün biçimi.
    whole: &'m Run,
    /// Sığdırma oranı.
    k: f64,
}

impl Sum<'_, '_, '_> {
    fn run(&mut self, run: Node) -> Run {
        let mut r = self.base.clone();
        let mut own = self.p.run_style(math::run_format(run));
        own.size = own.size.map(|s| fitted(s, self.k));
        r.over(&own);
        r
    }
}

impl math::Host for Sum<'_, '_, '_> {
    fn warn(&mut self, w: Warning) {
        self.p.warn.add(w);
    }

    fn own(&mut self, run: Node) -> Option<String> {
        let r = self.run(run);
        let mut own = String::new();
        if r.paint != self.whole.paint && !self.p.unseen {
            if let Some(Fill::Paint(p)) = &r.paint {
                let _ = write!(own, "fill: {p}, ");
            }
        }
        if r.size != self.whole.size {
            let _ = write!(own, "size: {}, ", pt(r.size.unwrap_or(18.0)));
        }
        Some(own)
    }

    fn words(&mut self, run: Node, text: &str) -> String {
        let r = self.run(run);
        self.p.write_in(text, None, &r, (0.0, 0.0))
    }
}

/// Öğede formülden başka yazı yok; öyle bir formül kendi satırında ve gösterim boyundadır.
fn alone(p: Node) -> bool {
    let whole = match p.parent() {
        Some(up) if p.local() == "m" => up,
        _ => p,
    };
    whole.children().filter(Node::is_element).all(|c| {
        let text = c.kid("t").and_then(|t| t.text());
        !matches!(c.local(), "r" | "fld") || text.is_none_or(|t| t.trim().is_empty())
    })
}

/// `buAutoNum` biçimi: `arabicPeriod`, `alphaLcParenR`…
fn numbered(n: i64, kind: &str) -> String {
    let (name, tail) = ["ParenBoth", "ParenR", "Period", "Plain", "Minus"]
        .iter()
        .find_map(|t| Some((kind.strip_suffix(t)?, *t)))
        .unwrap_or((kind, "Plain"));
    let body = match name {
        "alphaLc" => ordinal(n, "lowerLetter"),
        "alphaUc" => ordinal(n, "upperLetter"),
        "romanLc" => ordinal(n, "lowerRoman"),
        "romanUc" => ordinal(n, "upperRoman"),
        k if k.starts_with("circleNum") => match n {
            1..=10 => char::from_u32(0x245F + n as u32).unwrap_or('•').to_string(),
            _ => n.to_string(),
        },
        _ => n.to_string(),
    };
    match tail {
        "ParenBoth" => format!("({body})"),
        "ParenR" => format!("{body})"),
        "Period" => format!("{body}."),
        "Minus" => format!("- {body} -"),
        _ => body,
    }
}

fn ordinal(n: i64, format: &str) -> String {
    crate::docx::ordinal(n, format)
}

/// Şekil içi boşluk ölçüsü; tablolar da kullanır.
pub(crate) fn margin(n: Option<Node>, key: &str, default: f64) -> f64 {
    n.and_then(|n| n.attr(key))
        .and_then(emu_number)
        .unwrap_or(default)
        .clamp(0.0, 1000.0)
}

/// Yazısı olan gövde mi.
pub(crate) fn has_text(t: Node) -> bool {
    kids_of(Some(t), "p").any(|p| {
        p.descendants().any(|n| {
            n.is_element() && n.local() == "t" && n.text().is_some_and(|t| !t.trim().is_empty())
        })
    })
}
