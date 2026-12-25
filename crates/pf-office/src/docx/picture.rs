//! Resimler, şekiller, grafikler ve metin kutuları: `w:drawing` ve eski VML.

use std::fmt::Write;

use roxmltree::Node;

use super::body::{Env, Gap, Writer};
use super::linked::Linked;
use crate::drawing::color::{stroke, Fill};
use crate::drawing::paint::Painter;
use crate::drawing::shape::{group_map, insets, look, outline, Frame, Look};
use crate::drawing::{chart, emu, load_picture, Kit};
use crate::typeset::{pt, rgb};
use crate::warning::Warning;
use crate::xml::{parse, real, NodeExt};
use crate::OfficeError;

/// Sonradan yerine kod konan işaret; belge yazısında geçemez.
const MARK: &str = "\u{1}G\u{1}";

/// Çizimin paragrafa göre yeri.
pub(crate) enum Drawn {
    /// Yazının içinde.
    Inline(String),
    /// Yer kaplamadan üstüne ya da arkasına.
    Over(String),
    /// Yazı yanından akar.
    Wrap(Wrap),
}

/// Yazının yanından aktığı nesne; yerini motor ayırır (vendor/typst-layout, `wrap.rs`).
#[derive(Clone, Debug)]
pub(crate) struct Wrap {
    pub from: From,
    pub x: f64,
    pub y: f64,
    /// Yanına yazı girmez.
    pub alone: bool,
    /// Sayfaya sığmasa da olduğu yerde durur (Word'de üst ve alt bilgide).
    pub exact: bool,
    /// ODT nesnesinde yazılıdır: `exact` ise alt kenarın inebileceği yer, sayfanın tepesinden; değilse
    /// nesnenin altında kalan ve hücreyi büyütmeyen boşluk.
    pub reach: Option<f64>,
    /// Sayfaya sığmazsa bölünür (tablo).
    pub splits: bool,
    /// `x` bulunulan sütundan değil, sayfanın yazı alanından sayılır.
    pub across: bool,
    /// Nesne ve çevresindeki boşluk; Typst kodu.
    pub body: String,
}

/// Düşey konumun başlangıcı.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum From {
    /// Paragrafın ilk satırı.
    Line,
    /// Paragrafın üst aralığının başı.
    Paragraph,
    /// Yazı alanının tepesi; akış oraya varmışsa akıştaki yer.
    Top,
    /// Yazı alanının tepesi, kesin.
    TopExact,
    /// Öyle; kutunun yazılı yüksekliğini aşan kısmının (değer) kadarı yukarı doğru büyür.
    TopRising(f64),
    /// Kâğıdın tepesi; akış oraya varmışsa akıştaki yer. `y`den üst kenar boşluğu (değer) düşülmüştür:
    /// sayfanın yazı alanı başka yerden başlıyorsa farkı motor ekler.
    Paper(f64),
    /// Kâğıdın tepesi, kesin.
    PaperExact(f64),
}

impl Wrap {
    /// `shift`: paragrafın yazısı ile üst aralığının başı arasındaki uzaklık.
    pub fn code(&self, shift: f64) -> String {
        let (kind, at, y) = match self.from {
            From::Line => (1, "left", self.y),
            From::Paragraph => (1, "left", self.y - shift),
            From::Top => (2, "top + left", self.y),
            From::TopExact | From::TopRising(_) => (3, "top + left", self.y),
            From::Paper(_) => (12, "top + left", self.y),
            From::PaperExact(_) => (13, "top + left", self.y),
        };
        let kind = if self.splits && kind % 10 < 3 {
            kind + 4
        } else {
            kind
        };
        let more = match self.from {
            From::Paper(top) | From::PaperExact(top) => {
                (top * 100.0).round().clamp(0.0, 240_000.0) as u32
            }
            _ => self
                .reach
                .map_or(0, |r| 1 + (r * 10.0).clamp(0.0, 200_000.0) as u32),
        };
        let flags = u32::from(self.alone) + 2 * u32::from(self.exact) + 4 * more;
        // Sayfadan sayılan yatay yeri motor, nesnenin düştüğü sütuna çevirir.
        let x = self.x + if self.across { 1e5 } else { 0.0 };
        let place = |dy: &str, body: &str| {
            format!(
                "place({at}, dx: {}, dy: {dy}, clearance: {}pt, {body})",
                pt(x),
                kind * 1_000_000 + flags,
            )
        };
        match self.from {
            // `self.y` altta duran kutunun alt kenarıdır; boyu ancak dizilince bilinir.
            From::TopRising(share) => format!(
                "#context {{ let b = {}; {} }}\n",
                self.body,
                place(
                    &format!(
                        "calc.max({}, {} - measure(b).height * {share})",
                        pt(y.min(0.0)),
                        pt(y)
                    ),
                    "b"
                )
            ),
            _ => format!("#{}\n", place(&pt(y), &self.body)),
        }
    }
}

/// Sayfanın, yazı alanının ya da kenar boşluğunun yüzdesiyle yazılmış genişlik ve yükseklik (Word'ün
/// hazır kapakları ve üst bilgileri). Yanındaki kesin boyut başka bir sayfadan kalmış olabilir.
fn share_of_page(frame: Node, env: &Env) -> [Option<f64>; 2] {
    let [top, right, bottom, left] = env.margins;
    let (width, height) = env.page;
    let share = |k: &str, pct: &str, whole: &dyn Fn(&str) -> Option<f64>| {
        let size = frame.kid(k)?;
        let part = real(size.kid(pct)?.text()?)? / 1e5;
        let room = whole(size.attr("relativeFrom")?)?;
        (part > 0.0 && room > 1.0).then(|| (part * room).clamp(0.5, crate::drawing::MAX_SIDE))
    };
    [
        share("sizeRelH", "pctWidth", &|from| match from {
            "page" => Some(width),
            "margin" => Some(width - left - right),
            "leftMargin" | "insideMargin" => Some(left),
            "rightMargin" | "outsideMargin" => Some(right),
            _ => None,
        }),
        share("sizeRelV", "pctHeight", &|from| match from {
            "page" => Some(height),
            "margin" => Some(height - top - bottom),
            "topMargin" | "insideMargin" => Some(top),
            "bottomMargin" | "outsideMargin" => Some(bottom),
            _ => None,
        }),
    ]
}

/// Dikdörtgen, yazısı yatay ve yukarıdan başlayan, boyu yazısına uyan tek kutu.
fn fits_text(data: Node) -> bool {
    let Some(shape) = data.kid("wsp") else {
        return false;
    };
    let body = shape.kid("bodyPr");
    let plain = |k: &str, own: &str| {
        let value = body.and_then(|b| b.attr(k));
        value.is_none_or(|v| v == own)
    };
    let form = shape.kid("spPr").and_then(|p| p.kid("prstGeom"));
    let more = shape.kid("txbx").and_then(|t| t.attr("id")).is_some();
    body.is_some_and(|b| b.kid("spAutoFit").is_some())
        && plain("vert", "horz")
        && plain("anchor", "t")
        && plain("rot", "0")
        && !more
        && form.is_some_and(|f| f.attr("prst") == Some("rect"))
        && shape.find("txbxContent").is_some()
}

/// Yüzen nesnenin yeri.
#[derive(Default, Debug)]
struct Spot {
    from_x: String,
    align_x: String,
    x: f64,
    from_y: String,
    align_y: String,
    y: f64,
    /// Yazı üstünden ya da altından geçer.
    free: bool,
    /// Yazı yanına girmez.
    own_line: bool,
    /// Yazının girebildiği tek yan: `l` ya da `r`.
    side: &'static str,
    /// Yazının izlediği dış çizgi; nesnenin boyuna oranla.
    outline: Vec<(f64, f64)>,
    /// ODT: yazı alanının altına taşabilir, paragrafını sonraki sayfaya götürmez.
    stays: Option<bool>,
    /// Yazıyla arasındaki boşluk: üst, sağ, alt, sol.
    gap: [f64; 4],
    /// Boyu yazısına uyar.
    grows: bool,
}

impl Spot {
    /// Yazının giremediği yerler, motorun okuduğu biçimde (vendor/typst-layout, `wrap.rs`).
    /// `room`: yazı alanının genişliği ve yüksekliği.
    fn area(&self, f: Frame, room: (f64, f64)) -> String {
        const ROW: f64 = 4.0;
        let points: Vec<_> = self
            .outline
            .iter()
            .map(|(x, y)| (x * f.w, y * f.h))
            .collect();
        let mut rows = String::new();
        let mut y = 0.0;
        while y < f.h && points.len() > 2 {
            let end = (y + ROW).min(f.h);
            // Dış çizginin bu şeritteki en sol ve en sağ yeri.
            let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
            for (i, a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                let (a, b) = if a.1 <= b.1 { (*a, b) } else { (b, *a) };
                if a.1 > end || b.1 < y {
                    continue;
                }
                let at = |v: f64| {
                    if b.1 - a.1 < 1e-6 {
                        [a.0, b.0]
                    } else {
                        [a.0 + (b.0 - a.0) * (v.clamp(a.1, b.1) - a.1) / (b.1 - a.1); 2]
                    }
                };
                for x in at(y).into_iter().chain(at(end)) {
                    left = left.min(x);
                    right = right.max(x);
                }
            }
            if left <= right {
                let [t, r, _, l] = self.gap;
                let _ = write!(
                    rows,
                    ";{left:.2} {:.2} {:.2} {:.2}",
                    right + l + r,
                    y + t,
                    end + t
                );
            }
            y = end;
        }
        let [t, r, b, l] = self.gap;
        if rows.is_empty() && f.w + l + r > room.0 && f.h + t + b < room.1 {
            // Motor yazı alanından geniş nesneyi alan kadar sayar. Sayfayı dolduran nesne öyle
            // kalır: ardındaki yazı sonraki sayfaya geçer.
            // Büyüyen kutunun boyunu ancak motor bilir.
            let tall = if self.grows { 1e5 } else { f.h + t + b };
            let _ = write!(rows, ";0 {:.2} 0 {tall:.2}", f.w + l + r);
        }
        if rows.is_empty() && self.side.is_empty() {
            return rows;
        }
        format!("metadata(\"pf-wrap {}{rows}\") + ", self.side)
    }
}

impl Writer<'_, '_> {
    fn kit(&self) -> Kit<'_> {
        Kit {
            palette: self.palette,
            fonts: self.fonts,
            locale: self.locale,
            cells: None,
        }
    }

    /// `w:drawing`.
    pub(crate) fn drawing(&mut self, n: Node, env: &Env) -> Result<Vec<Drawn>, OfficeError> {
        let mut out = vec![];
        for frame in n.children().filter(|c| c.is_element()) {
            let ext = frame.kid("extent");
            let w = emu(ext.and_then(|e| e.attr("cx")))
                .unwrap_or(72.0)
                .clamp(0.5, crate::drawing::MAX_SIDE);
            let h = emu(ext.and_then(|e| e.attr("cy")))
                .unwrap_or(72.0)
                .clamp(0.0, crate::drawing::MAX_SIDE);
            let [wide, tall] = share_of_page(frame, env);
            let (w, h) = (wide.unwrap_or(w), tall.unwrap_or(h));
            let hidden = frame
                .kid("docPr")
                .is_some_and(|d| matches!(d.attr("hidden"), Some("1" | "true")));
            let Some(data) = frame.find("graphicData").filter(|_| !hidden) else {
                continue;
            };
            let anchored = frame.local() == "anchor";
            // Yan yatırılmış nesnenin yeri de yatıktır; yazılı boyutlar dönmeden öncekilerdir.
            let turn = data
                .children()
                .find_map(|c| {
                    let pr = c.kid("spPr").or_else(|| c.kid("grpSpPr"))?;
                    Some(Frame::read(pr.kid("xfrm")?)?.turn)
                })
                .unwrap_or(0.0);
            let lies = !self.open_document && (45.0..135.0).contains(&(turn.rem_euclid(180.0)));
            let across = if lies { h } else { w };
            // Satır içi nesne sütundan geniş olamaz.
            let k = if anchored {
                1.0
            } else {
                (env.width / across).min(1.0)
            };
            let f = Frame {
                w: w * k,
                h: h * k,
                ..Default::default()
            };
            // ODT metin kutusu ve Word'ün "yazıya göre boyutlandır"ı: yazılı yükseklik en azıdır,
            // gerisini içerik belirler.
            let grows = ext.and_then(|e| e.attr("pfGrow")) == Some("1")
                || !self.open_document && turn == 0.0 && fits_text(data);
            let grown = if grows {
                self.grown(data, f, env)?
            } else {
                None
            };
            let mut code = String::new();
            for c in data
                .children()
                .filter(|c| c.is_element() && grown.is_none())
            {
                code += &self.item(c, f, env, 0)?;
            }
            // Çizilemeyen satır içi nesnenin yeri boş kalır; yazı ve sayfalar kaymaz.
            if code.is_empty() && anchored && grown.is_none() {
                continue;
            }
            if let Some(body) = grown {
                let fixed = format!("box(width: {}, height: {})[{MARK}]", pt(f.w), pt(f.h));
                // Alta ya da ortaya dayanan kutunun büyüyen boyundan yukarı giden pay.
                let rise = frame.attr("pfRise").and_then(real).unwrap_or(0.0);
                out.push(if anchored {
                    let mut at = spot(frame);
                    at.grows = true;
                    match self.put_at(&at, f, MARK, env) {
                        Drawn::Wrap(w) if rise > 0.0 && w.from == From::TopExact => {
                            Drawn::Wrap(Wrap {
                                from: From::TopRising(rise),
                                y: w.y + (f.h + at.gap[0] + at.gap[2]) * rise,
                                body: w.body.replacen(&fixed, &body, 1),
                                ..w
                            })
                        }
                        Drawn::Wrap(w) => Drawn::Wrap(Wrap {
                            body: w.body.replacen(&fixed, &body, 1),
                            ..w
                        }),
                        Drawn::Over(c) => Drawn::Over(c.replacen(&fixed, &body, 1)),
                        d => d,
                    }
                } else {
                    let share = frame.attr("pfShare").and_then(real).unwrap_or(0.0);
                    let [t, r, b, l] = gaps(frame, 0.0);
                    // `pad` içerideki satırın taban çizgisini dışarı geçirir, `grid` geçirmez.
                    Drawn::Inline(format!(
                        "#box(baseline: {:.1}%, grid(inset: (top: {}, right: {}, bottom: {}, left: {}), {body}))",
                        share * 100.0,
                        pt(t),
                        pt(r),
                        pt(b),
                        pt(l)
                    ))
                });
                continue;
            }
            let spot = anchored.then(|| spot(frame));
            let mut f = f;
            if lies {
                let shift = (f.h - f.w) / 2.0;
                code = format!(
                    "#place(top + left, dx: {}, dy: {}, box(width: {}, height: {})[{code}])",
                    pt(shift),
                    pt(-shift),
                    pt(f.w),
                    pt(f.h)
                );
                (f.w, f.h) = (f.h, f.w);
            }
            if let Some(spot) = spot {
                out.push(self.put_at(&spot, f, &code, env));
            } else {
                // Çerçeve ve gölge payı satırda yer tutar.
                let room = frame.kid("effectExtent");
                let [left, top, right, bottom] = ["l", "t", "r", "b"].map(|k| {
                    let v = emu(room.and_then(|e| e.attr(k)));
                    v.unwrap_or(0.0).clamp(0.0, 100.0)
                });
                let mut code = format!("#box(width: {}, height: {})[{code}]", pt(f.w), pt(f.h));
                if left + top + right + bottom > 0.0 {
                    code = format!(
                        "#box(width: {}, height: {})[#place(top + left, dx: {}, dy: {})[{code}]]",
                        pt(f.w + left + right),
                        pt(f.h + top + bottom),
                        pt(left),
                        pt(top)
                    );
                }
                out.push(Drawn::Inline(code));
            }
        }
        Ok(out)
    }

    /// Yüksekliği içeriğine uyan metin kutusu; Typst ifadesi.
    fn grown(&mut self, data: Node, f: Frame, env: &Env) -> Result<Option<String>, OfficeError> {
        let Some(n) = data.kid("wsp") else {
            return Ok(None);
        };
        let l = look(n, self.kit());
        let [left, top, right, bottom] = insets(n.kid("bodyPr"));
        let text = n.find("txbxContent");
        let room = (f.w - left - right).max(1.0);
        let code = match Linked::read(n.kid("bodyPr"), false) {
            Some(link) => {
                let text = self.frame_text(text, &link, (room, None), None, env)?;
                text.unwrap_or("none".into())
            }
            None => {
                let mut inner = env.clone();
                inner.depth += 1;
                inner.solid = !self.open_document;
                inner.width = room;
                inner.para = self.styles.para.clone();
                inner.run = self.styles.run.clone();
                if let Some(color) = l.text.as_ref().filter(|_| !self.open_document) {
                    inner.table = None;
                    inner.run.color = Some(color.0.clone());
                }
                let mut nodes = vec![];
                if let Some(t) = text {
                    super::body::flatten(t, &mut nodes);
                }
                let mut gap = Gap::start();
                let code = self.story(&nodes, &inner, &mut gap)?;
                format!("block(width: 100%)[{code}]")
            }
        };
        let line = l
            .line
            .as_ref()
            .map_or("none".to_owned(), |l| l.code.clone());
        let inside = format!(
            "grid(columns: (0pt, 1fr), block(height: {}, breakable: false), {code})",
            pt((f.h - top - bottom).max(0.0))
        );
        let shell = format!(
            "width: {}, inset: (left: {}, top: {}, right: {}, bottom: {}), fill: {}, stroke: {line}",
            pt(f.w),
            pt(left),
            pt(top),
            pt(right),
            pt(bottom),
            l.fill.paint().unwrap_or("none"),
        );
        // Sayfadan yüksek kutunun içindeki tablo da bütünüyle dizilsin: boyu önce sınırsız ölçülür.
        Ok(Some(if text.is_some_and(|t| t.find("tbl").is_some()) {
            format!(
                "context {{ let b = {inside}; box({shell}, height: measure(b, width: {}).height + {}, b) }}",
                pt(room),
                pt(top + bottom)
            )
        } else {
            format!("box({shell}, {inside})")
        }))
    }

    /// Nesneyi yerine koyar; gerekirse yazının yanından akmasını kaydeder.
    fn put_at(&mut self, s: &Spot, f: Frame, code: &str, env: &Env) -> Drawn {
        let [mt, mr, mb, ml] = env.margins;
        let (pw, ph) = env.page;
        // Yatay: sütunun sol kenarından.
        let (from, room) = match s.from_x.as_str() {
            "page" => (-env.left_margin, pw),
            "leftMargin" | "insideMargin" => (-env.left_margin, ml),
            "rightMargin" | "outsideMargin" => (pw - mr - env.left_margin, mr),
            "margin" => (ml - env.left_margin, pw - ml - mr),
            _ => (0.0, env.width),
        };
        let x = match s.align_x.as_str() {
            "center" => from + (room - f.w) / 2.0,
            "right" | "outside" => from + room - f.w,
            "left" | "inside" => from,
            _ => from + s.x,
        };
        // Düşey: paragraftan ya da sayfanın tepesinden.
        let page_y = match s.from_y.as_str() {
            "page" => Some((0.0, ph)),
            "margin" => Some((mt, ph - mt - mb)),
            "topMargin" => Some((0.0, mt)),
            "bottomMargin" => Some((ph - mb, mb)),
            _ => None,
        }
        .map(|(from, room)| match s.align_y.as_str() {
            "center" => from + (room - f.h) / 2.0,
            "bottom" | "outside" => from + room - f.h,
            "top" | "inside" => from,
            _ => from + s.y,
        });
        let body = format!("box(width: {}, height: {})[{code}]", pt(f.w), pt(f.h));
        let near = page_y.is_none();
        let y = page_y.unwrap_or(s.y);
        let across = env.in_columns()
            && matches!(
                s.from_x.as_str(),
                "page" | "margin" | "leftMargin" | "rightMargin" | "insideMargin" | "outsideMargin"
            );
        // Yazı alanının tepesi; altlığınki yüksekliği ölçülmeden bilinmez.
        let origin = if env.banner { env.banner_top } else { Some(mt) };
        // ODT'nin üst ve alt bilgilerinde yazı nesnelerin yanından akmaz.
        let free = s.free || env.banner && self.open_document;
        if !free && (near || env.depth == 0 && origin.is_some()) {
            self.wrapped = true;
            let [t, r, b, l] = s.gap;
            let paper = matches!(s.from_y.as_str(), "page" | "topMargin" | "bottomMargin");
            return Drawn::Wrap(Wrap {
                from: match near {
                    true => From::Line,
                    _ if paper && !env.banner && !self.open_document => From::PaperExact(mt),
                    _ => From::TopExact,
                },
                x: x - l,
                y: y - t - if near { 0.0 } else { origin.unwrap_or(mt) },
                alone: s.own_line,
                exact: match s.stays {
                    Some(stays) => stays,
                    None => env.banner && env.depth == 0 && !self.open_document,
                },
                reach: match s.stays {
                    Some(true) => Some(ph - mt),
                    Some(false) => Some(b),
                    None => self.open_document.then_some(0.0),
                },
                splits: false,
                across,
                body: format!(
                    "{}pad(top: {}, right: {}, bottom: {}, left: {}, {body})",
                    s.area(f, (env.width, ph - mt - mb)),
                    pt(t),
                    pt(r),
                    pt(b),
                    pt(l)
                ),
            });
        }
        Drawn::Over(if across {
            let y = if near {
                pt(y)
            } else {
                format!("{} - here().position().y", pt(y))
            };
            format!(
                "#context place(top + left, dx: {} - here().position().x, dy: {y}, {body})",
                pt(x + env.left_margin)
            )
        } else {
            place(x, y, near, &body)
        })
    }

    /// Tek bir çizim öğesi; `f` boyutunu verir, konum kapsayıcınındır.
    fn item(&mut self, n: Node, f: Frame, env: &Env, depth: usize) -> Result<String, OfficeError> {
        if depth > 16 {
            self.warn.add(Warning::Shape);
            return Ok(String::new());
        }
        let own = n
            .kid("spPr")
            .or_else(|| n.kid("grpSpPr"))
            .and_then(|p| p.kid("xfrm"))
            .and_then(Frame::read)
            .unwrap_or_default();
        let f = Frame {
            turn: own.turn,
            flip: own.flip,
            ..f
        };
        let body = match n.local() {
            "pic" => {
                let l = look(n, self.kit());
                let mut code = self.picture(n, f, env)?;
                // ODT: resimle doldurulmuş yuvarlak şekil.
                let round = n.kid("spPr").and_then(|p| p.kid("prstGeom"));
                let round = match round.filter(|_| self.open_document) {
                    Some(g) if g.attr("prst") == Some("ellipse") => Some("50%".to_owned()),
                    Some(g) if g.attr("prst") == Some("roundRect") => {
                        let share = g
                            .find("gd")
                            .and_then(|g| g.attr("fmla")?.strip_prefix("val ").and_then(real))
                            .unwrap_or(16_667.0);
                        Some(pt(f.w.min(f.h) * (share / 1e5).clamp(0.0, 0.5)))
                    }
                    _ => None,
                };
                if let Some(r) = round.filter(|_| !code.is_empty()) {
                    code = format!(
                        "#place(top + left, box(width: {}, height: {}, radius: {r}, clip: true)[{code}])",
                        pt(f.w),
                        pt(f.h)
                    );
                }
                if l.line.is_some() && !code.is_empty() {
                    code += &outline(
                        n,
                        f,
                        &Look {
                            fill: Fill::None,
                            ..l
                        },
                    )
                    .0;
                }
                code
            }
            "wsp" | "sp" => {
                let l = look(n, self.kit());
                let (mut code, known) = outline(n, f, &l);
                if !known {
                    self.warn.add(Warning::Shape);
                }
                if l.fill == Fill::None && l.line.is_none() {
                    code.clear();
                }
                // ODT: boyu sabit çerçeveye sığmayan yazı görünmez ya da bağlı çerçeveye geçer.
                let b = n.kid("bodyPr");
                let clips = b.and_then(|b| b.attr("pfClip")) == Some("1");
                let text = n.find("txbxContent");
                if let Some(link) = clips.then(|| Linked::read(b, true)).flatten() {
                    let [left, top, right, bottom] = insets(b);
                    let room = (f.w - left - right, Some((f.h - top - bottom).max(1.0)));
                    let anchor = b.and_then(|b| b.attr("anchor"));
                    if let Some(text) = self.frame_text(text, &link, room, anchor, env)? {
                        let _ = write!(
                            code,
                            "#place(top + left, box(width: {}, height: {}, clip: true, place(top + left, dx: {}, dy: {}, {text})))",
                            pt(f.w),
                            pt(f.h),
                            pt(left),
                            pt(top)
                        );
                    }
                } else if let Some(t) = text {
                    let anchor = b.and_then(|b| b.attr("anchor"));
                    let color = l.text.map(|c| c.0);
                    let vert = b.and_then(|b| b.attr("vert"));
                    code += &self.text_box(t, f, insets(b), anchor, vert, color, env)?;
                }
                code
            }
            "chart" => {
                let rel = n
                    .attr("id")
                    .and_then(|i| env.rels.get(i))
                    .filter(|r| !r.external);
                let text = match rel {
                    Some(r) => self.pkg.text(&r.target)?,
                    None => None,
                };
                let code = match &text {
                    Some(t) => chart::chart(parse(t)?.root_element(), f.w, f.h, self.kit()),
                    None => None,
                };
                if code.is_none() {
                    self.warn.add(Warning::Chart);
                }
                code.map_or(String::new(), |c| format!("#place(top + left)[{c}]"))
            }
            "graphicFrame" => {
                let mut out = String::new();
                for c in n
                    .find("graphicData")
                    .into_iter()
                    .flat_map(|d| d.children())
                    .filter(Node::is_element)
                {
                    out += &self.item(c, f, env, depth + 1)?;
                }
                out
            }
            "wgp" | "grpSp" | "wpc" => {
                let x = n.kid("grpSpPr").and_then(|p| p.kid("xfrm"));
                let map = group_map(
                    x,
                    Frame {
                        x: 0.0,
                        y: 0.0,
                        ..f
                    },
                );
                let mut out = String::new();
                for k in n.children().filter(Node::is_element) {
                    let x = k
                        .kid("spPr")
                        .or_else(|| k.kid("grpSpPr"))
                        .and_then(|p| p.kid("xfrm"))
                        .or_else(|| k.kid("xfrm"));
                    if let Some(kf) = x.and_then(Frame::read) {
                        out += &self.item(k, map(kf), env, depth + 1)?;
                    }
                }
                out
            }
            "relIds" => {
                // SmartArt'ın Office'in kaydettiği çizimi (`drawing/diagram.rs`).
                let mut p = Painter::new(
                    Kit {
                        palette: self.palette,
                        fonts: self.fonts,
                        locale: self.locale,
                        cells: None,
                    },
                    self.pkg,
                    env.rels,
                    &mut self.images,
                    &mut self.image_names,
                    self.warn,
                );
                let code = p.diagram(n, f, depth);
                if let Some(e) = p.failed {
                    return Err(e);
                }
                code
            }
            "bg" | "whole" | "cNvGrpSpPr" | "cNvPr" => String::new(),
            _ => {
                self.warn.add(Warning::Shape);
                String::new()
            }
        };
        Ok(if body.is_empty() {
            body
        } else {
            f.place(&body)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn text_box(
        &mut self,
        t: Node,
        f: Frame,
        [l, top, r, b]: [f64; 4],
        anchor: Option<&str>,
        vert: Option<&str>,
        color: Option<String>,
        env: &Env,
    ) -> Result<String, OfficeError> {
        if env.depth > 12 {
            self.warn.add(Warning::TextBox);
            return Ok(String::new());
        }
        let turn = match vert {
            Some("vert270") => -90.0,
            Some("vert" | "eaVert") => 90.0,
            _ => 0.0,
        };
        let (w, h) = ((f.w - l - r).max(1.0), (f.h - top - b).max(1.0));
        let (bw, bh) = if turn == 0.0 { (w, h) } else { (h, w) };
        let mut nodes = vec![];
        super::body::flatten(t, &mut nodes);
        let mut inner = env.clone();
        inner.depth += 1;
        inner.solid = !self.open_document;
        inner.width = bw;
        // Yüzen nesnelerin konumu kutunun içinde sütuna göre hesaplanır.
        inner.para = self.styles.para.clone();
        inner.run = self.styles.run.clone();
        inner.table = None;
        if color.is_some() {
            inner.run.color = color;
        }
        let mut gap = Gap::start();
        let code = self.story(&nodes, &inner, &mut gap)?;
        if !code.contains("#r")
            && !code.contains("#box")
            && !code.contains("table(")
            && !code.contains("#place")
        {
            return Ok(String::new());
        }
        let align = match anchor {
            Some("ctr") => "horizon",
            Some("b") => "bottom",
            _ => "top",
        };
        let body = format!(
            "box(width: {}, height: {}, align({align} + left, block(width: 100%, breakable: false)[{code}]))",
            pt(bw), pt(bh)
        );
        let body = if turn == 0.0 {
            body
        } else {
            format!(
                "box(width: {}, height: {}, place(center + horizon, rotate({turn}deg, {body})))",
                pt(w),
                pt(h)
            )
        };
        Ok(format!(
            "#place(top + left, dx: {}, dy: {}, {body})",
            pt(l),
            pt(top)
        ))
    }

    fn picture(&mut self, pic: Node, f: Frame, env: &Env) -> Result<String, OfficeError> {
        let mut name = None;
        let blips: Vec<Node> = pic
            .descendants()
            .filter(|n| n.is_element() && n.local() == "blip")
            .collect();
        for (i, blip) in blips.iter().enumerate() {
            let Some(id) = blip.attr("embed") else {
                if blip.attr("link").is_some() {
                    self.warn.add(Warning::ExternalImage);
                }
                continue;
            };
            // Mac Word'ün PDF resminin yanında PNG yedeği durur; tanınan ilk resim alınır.
            let known = env
                .rels
                .get(id)
                .is_some_and(|r| !r.target.to_lowercase().ends_with(".pdf"));
            if !known && i + 1 < blips.len() {
                continue;
            }
            name = self.image(id, env)?;
            if name.is_some() {
                break;
            }
        }
        let Some(name) = name else {
            return Ok(String::new());
        };
        let [l, t, r, b] = pic.find("srcRect").map_or([0.0; 4], |r| {
            ["l", "t", "r", "b"].map(|k| {
                r.attr(k)
                    .and_then(real)
                    .unwrap_or(0.0)
                    .clamp(-95_000.0, 95_000.0)
                    / 1e5
            })
        });
        let (fw, fh) = (f.w / (1.0 - l - r).max(0.01), f.h / (1.0 - t - b).max(0.01));
        Ok(format!(
            "#place(top + left, box(width: {}, height: {}, clip: true, place(top + left, dx: {}, dy: {}, image(\"{name}\", width: {}, height: {}, fit: \"stretch\"))))",
            pt(f.w), pt(f.h), pt(-fw * l), pt(-fh * t), pt(fw), pt(fh)
        ))
    }

    /// Belgedeki resmi belleğe alır; motorun gördüğü adı döndürür.
    pub(crate) fn image(&mut self, id: &str, env: &Env) -> Result<Option<String>, OfficeError> {
        let Some(rel) = env.rels.get(id) else {
            return Ok(None);
        };
        if rel.external {
            self.warn.add(Warning::ExternalImage);
            return Ok(None);
        }
        let name = load_picture(
            self.pkg,
            &rel.target,
            &mut self.images,
            &mut self.image_names,
        )?;
        if name.is_none() {
            self.warn.add(Warning::UnsupportedImage);
        }
        Ok(name)
    }

    /// Eski biçim: `w:pict` ve `w:object`.
    pub(crate) fn vml(&mut self, n: Node, env: &Env) -> Result<Vec<Drawn>, OfficeError> {
        let mut out = vec![];
        for s in n.children().filter(|c| c.is_element()) {
            if matches!(s.local(), "shapetype" | "OLEObject" | "control") {
                continue;
            }
            let css = Css(s.attr("style").unwrap_or(""));
            if css.get("visibility") == Some("hidden") {
                continue;
            }
            let k = if css.get("position") == Some("absolute") {
                f64::INFINITY
            } else {
                env.width
            };
            let (w, h) = (
                match rule_width(s, env.width) {
                    Some(w) => w,
                    None => css.size("width").unwrap_or(100.0),
                },
                css.size("height").unwrap_or(20.0),
            );
            let scale = (k / w).min(1.0);
            let f = Frame {
                w: w.clamp(0.0, 3000.0) * scale,
                h: h.clamp(0.0, 3000.0) * scale,
                ..Default::default()
            };
            let code = self.vml_item(s, f, env, 0)?;
            if code.is_empty() {
                continue;
            }
            if css.get("position") == Some("absolute") {
                let side = |k: &str| css.get(k).unwrap_or("").to_owned();
                let wrap = s.kid("wrap").and_then(|w| w.attr("type"));
                let named = |v: String| match v.as_str() {
                    "text" | "char" | "line" => String::new(),
                    "left-margin-area" => "leftMargin".into(),
                    "right-margin-area" => "rightMargin".into(),
                    "top-margin-area" => "topMargin".into(),
                    "bottom-margin-area" => "bottomMargin".into(),
                    _ => v,
                };
                let spot = Spot {
                    from_x: named(side("mso-position-horizontal-relative")),
                    align_x: side("mso-position-horizontal"),
                    x: css.size("margin-left").or(css.size("left")).unwrap_or(0.0),
                    from_y: named(side("mso-position-vertical-relative")),
                    align_y: side("mso-position-vertical"),
                    y: css.size("margin-top").or(css.size("top")).unwrap_or(0.0),
                    free: !matches!(wrap, Some("square" | "tight" | "through")),
                    own_line: wrap == Some("topAndBottom"),
                    side: match s.kid("wrap").and_then(|w| w.attr("side")) {
                        Some("left") => "l",
                        Some("right") => "r",
                        _ => "",
                    },
                    outline: vec![],
                    stays: None,
                    gap: [0.0, 9.0, 0.0, 9.0],
                    grows: false,
                };
                out.push(self.put_at(&spot, f, &code, env));
            } else {
                out.push(Drawn::Inline(format!(
                    "#box(width: {}, height: {})[{code}]",
                    pt(f.w),
                    pt(f.h)
                )));
            }
        }
        Ok(out)
    }

    fn vml_item(
        &mut self,
        s: Node,
        f: Frame,
        env: &Env,
        depth: usize,
    ) -> Result<String, OfficeError> {
        if depth > 16 {
            self.warn.add(Warning::Shape);
            return Ok(String::new());
        }
        let css = Css(s.attr("style").unwrap_or(""));
        let mut out = String::new();
        if s.local() == "group" {
            let pair = |k: &str, d: (f64, f64)| {
                let v = s.attr(k)?;
                let (a, b) = v.split_once(',')?;
                Some((real(a).unwrap_or(d.0), real(b).unwrap_or(d.1)))
            };
            let (ow, oh) = pair("coordsize", (1000.0, 1000.0)).unwrap_or((1000.0, 1000.0));
            let (ox, oy) = pair("coordorigin", (0.0, 0.0)).unwrap_or((0.0, 0.0));
            let (kx, ky) = (f.w / ow.max(1.0), f.h / oh.max(1.0));
            for c in s.children().filter(Node::is_element) {
                let css = Css(c.attr("style").unwrap_or(""));
                let raw = |k: &str| css.get(k).and_then(real);
                let (Some(w), Some(h)) = (raw("width"), raw("height")) else {
                    continue;
                };
                let g = Frame {
                    x: (raw("left").unwrap_or(0.0) - ox) * kx,
                    y: (raw("top").unwrap_or(0.0) - oy) * ky,
                    w: (w * kx).clamp(0.0, 3000.0),
                    h: (h * ky).clamp(0.0, 3000.0),
                    ..Default::default()
                };
                let code = self.vml_item(c, g, env, depth + 1)?;
                if !code.is_empty() {
                    out += &g.place(&code);
                }
            }
            return Ok(out);
        }
        let off = |k: &str| matches!(s.attr(k), Some("f" | "false"));
        let color = |v: Option<&str>| v.and_then(css_color).and_then(|c| rgb(&c));
        let picture = s.kid("imagedata");
        let kind = s.attr("type").unwrap_or("");
        let drawn = matches!(s.local(), "rect" | "roundrect" | "oval" | "line");
        let text = s.find("txbxContent");
        // `v:shape`in çizgi yolu çözülmez; metin kutusu ve dikdörtgen türleri çizilir.
        let boxy = drawn
            || kind.contains("t202")
            || kind.contains("t1") && kind.ends_with("_t1")
            || text.is_some();
        if picture.is_none() && boxy {
            let filled = !off("filled") && s.kid("fill").and_then(|f| f.attr("on")) != Some("f");
            let fill = if filled {
                color(s.attr("fillcolor")).unwrap_or("white".into())
            } else {
                "none".into()
            };
            let width = s.attr("strokeweight").and_then(length).unwrap_or(0.75);
            let line = (!off("stroked")).then(|| {
                stroke(
                    width.clamp(0.1, 50.0),
                    &color(s.attr("strokecolor")).unwrap_or("black".into()),
                    None,
                )
            });
            let line = line.map_or("none".to_owned(), |l| l.code);
            let (w, h) = (pt(f.w), pt(f.h));
            let _ = match s.local() {
                "oval" => write!(out, "#place(top + left, ellipse(width: {w}, height: {h}, fill: {fill}, stroke: {line}))"),
                "roundrect" => write!(
                    out,
                    "#place(top + left, rect(width: {w}, height: {h}, fill: {fill}, stroke: {line}, radius: {}))",
                    pt(f.w.min(f.h) * 0.2)
                ),
                "line" => {
                    let p = |k: &str| {
                        let (a, b) = s.attr(k)?.split_once(',')?;
                        Some((length(a)?, length(b)?))
                    };
                    match (p("from"), p("to")) {
                        (Some(a), Some(b)) => write!(
                            out,
                            "#place(top + left, line(start: ({}, {}), end: ({}, {}), stroke: {line}))",
                            pt(a.0), pt(a.1), pt(b.0), pt(b.1)
                        ),
                        _ => Ok(()),
                    }
                }
                _ => write!(out, "#place(top + left, rect(width: {w}, height: {h}, fill: {fill}, stroke: {line}))"),
            };
        } else if picture.is_none() && !is_rule(s) {
            self.warn.add(Warning::Shape);
        }
        if let Some(id) = picture.and_then(|p| p.attr("id")) {
            if let Some(name) = self.image(id, env)? {
                let _ = write!(
                    out,
                    "#place(top + left, image(\"{name}\", width: {}, height: {}, fit: \"stretch\"))",
                    pt(f.w), pt(f.h)
                );
            }
        }
        if let Some(t) = text {
            let inset = s.kid("textbox").and_then(|t| t.attr("inset")).unwrap_or("");
            let mut p = [7.2, 3.6, 7.2, 3.6];
            for (v, i) in p.iter_mut().zip(inset.split(',')) {
                *v = length(i).unwrap_or(*v);
            }
            let anchor = match css.get("v-text-anchor") {
                Some("middle") => Some("ctr"),
                Some("bottom") => Some("b"),
                _ => None,
            };
            let vert = s
                .kid("textbox")
                .and_then(|t| t.attr("style"))
                .filter(|c| c.contains("vertical"))
                .map(|c| {
                    if c.contains("bottom-to-top") {
                        "vert270"
                    } else {
                        "vert"
                    }
                });
            out += &self.text_box(t, f, p, anchor, vert, None, env)?;
        }
        Ok(out)
    }
}

fn spot(frame: Node) -> Spot {
    let pos = |k: &str| {
        // Yüzdeyle verilen konumun puntolu karşılığı `Fallback` içindedir.
        let p = frame.kid(k).or_else(|| {
            frame
                .kids("AlternateContent")
                .filter_map(|a| a.kid("Fallback")?.kid(k))
                .next()
        });
        let from = p.and_then(|p| p.attr("relativeFrom")).unwrap_or("");
        let align = p
            .and_then(|p| p.kid("align"))
            .and_then(|a| a.text())
            .unwrap_or("");
        let off = emu(p.and_then(|p| p.kid("posOffset")).and_then(|o| o.text()));
        (
            from.to_owned(),
            align.trim().to_owned(),
            off.unwrap_or(0.0)
                .clamp(-crate::drawing::MAX_SIDE, crate::drawing::MAX_SIDE),
        )
    };
    let (from_x, align_x, x) = pos("positionH");
    let (from_y, align_y, y) = pos("positionV");
    let kinds = ["wrapSquare", "wrapTight", "wrapThrough", "wrapTopAndBottom"];
    let wrap = kinds.iter().find_map(|k| frame.kid(k));
    let tight = wrap.filter(|w| matches!(w.local(), "wrapTight" | "wrapThrough"));
    let number = |n: Node, k: &str| n.attr(k).and_then(real).map(|v| v / 21_600.0);
    let outline: Vec<_> = tight
        .and_then(|w| w.kid("wrapPolygon"))
        .iter()
        .flat_map(|p| p.children().filter(Node::is_element))
        .take(2000)
        .filter_map(|n| Some((number(n, "x")?, number(n, "y")?)))
        .map(|(x, y)| (x.clamp(-1.0, 2.0), y.clamp(-1.0, 2.0)))
        .collect();
    let gap = |k: &str, d: f64| emu(frame.attr(k)).unwrap_or(d).clamp(0.0, 72.0);
    Spot {
        grows: false,
        from_x,
        align_x,
        x,
        from_y,
        align_y,
        y,
        // "Yazının arkasında" yalnız yazıyı sarmayan nesne için anlamlıdır.
        free: wrap.is_none(),
        own_line: wrap.is_some_and(|w| w.local() == "wrapTopAndBottom"),
        side: match wrap.and_then(|w| w.attr("wrapText")) {
            Some("left") => "l",
            Some("right") => "r",
            _ => "",
        },
        // Dış çizgiyi izleyen yazıyla yalnız yanlardan boşluk bırakılır.
        gap: [
            if tight.is_some() {
                0.0
            } else {
                gap("distT", 0.0)
            },
            gap("distR", 9.0),
            if tight.is_some() {
                0.0
            } else {
                gap("distB", 0.0)
            },
            gap("distL", 9.0),
        ],
        outline,
        stays: frame.attr("pfStays").map(|s| s == "1"),
    }
}

/// Nesnenin çevresindeki boşluk: üst, sağ, alt, sol. `side`: yazılmamış yanların genişliği.
fn gaps(frame: Node, side: f64) -> [f64; 4] {
    [
        ("distT", 0.0),
        ("distR", side),
        ("distB", 0.0),
        ("distL", side),
    ]
    .map(|(k, d)| emu(frame.attr(k)).unwrap_or(d).clamp(0.0, 72.0))
}

/// `near`: y paragraftan; değilse sayfanın tepesinden.
pub(crate) fn place(x: f64, y: f64, near: bool, body: &str) -> String {
    if near {
        format!("#place(top + left, dx: {}, dy: {}, {body})", pt(x), pt(y))
    } else {
        format!(
            "#context place(top + left, dx: {}, dy: {} - here().position().y, {body})",
            pt(x),
            pt(y)
        )
    }
}

/// Satır içindeki eski biçim nesnenin genişliği.
pub(crate) fn flow_width(s: Node) -> Option<f64> {
    if !s.is_element() || matches!(s.local(), "shapetype" | "OLEObject" | "control") {
        return None;
    }
    let css = Css(s.attr("style").unwrap_or(""));
    if css.get("position") == Some("absolute") {
        return None;
    }
    css.size("width").map(|w| w.clamp(0.0, 3000.0))
}

fn is_rule(s: Node) -> bool {
    s.is_element() && matches!(s.attr("hr"), Some("t" | "true"))
}

/// İçinde yatay çizgi (`o:hr`) var mı?
pub(crate) fn ruled(pict: Node) -> bool {
    pict.children().any(is_rule)
}

/// Yatay çizgi satır boyunca uzanır; yalnız yüzdesi yazılıysa kısalır.
fn rule_width(s: Node, room: f64) -> Option<f64> {
    if !is_rule(s) {
        return None;
    }
    let part = s.attr("hrpct").and_then(real).filter(|p| *p > 0.0);
    Some(room * (part.unwrap_or(1000.0) / 1000.0).min(1.0))
}

struct Css<'a>(&'a str);

impl Css<'_> {
    fn get(&self, k: &str) -> Option<&str> {
        self.0
            .split(';')
            .filter_map(|p| p.split_once(':'))
            .find(|(a, _)| a.trim().eq_ignore_ascii_case(k))
            .map(|(_, v)| v.trim())
    }
    fn size(&self, k: &str) -> Option<f64> {
        self.get(k).and_then(length)
    }
}

/// CSS uzunluğu, punto. Birimsiz sayı VML'de pikseldir.
fn length(v: &str) -> Option<f64> {
    let v = v.trim();
    for (unit, k) in [
        ("pt", 1.0),
        ("in", 72.0),
        ("cm", 28.3465),
        ("mm", 2.83465),
        ("px", 0.75),
        ("pc", 12.0),
    ] {
        if let Some(n) = v.strip_suffix(unit) {
            return real(n).map(|n| (n * k).clamp(-5000.0, 5000.0));
        }
    }
    if v.is_empty() {
        return None;
    }
    // Birimsiz büyük sayılar EMU'dur.
    real(v).map(|n| {
        if n.abs() > 20_000.0 {
            n / 12_700.0
        } else {
            n * 0.75
        }
        .clamp(-5000.0, 5000.0)
    })
}

fn css_color(v: &str) -> Option<String> {
    let v = v.split_whitespace().next()?;
    if let Some(h) = v.strip_prefix('#') {
        return match h.len() {
            6 => Some(h.to_uppercase()),
            3 => Some(
                h.chars()
                    .flat_map(|c| [c, c])
                    .collect::<String>()
                    .to_uppercase(),
            ),
            _ => None,
        };
    }
    Some(
        match v {
            "black" | "windowText" => "000000",
            "white" | "window" => "FFFFFF",
            "red" => "FF0000",
            "blue" => "0000FF",
            "green" => "008000",
            "yellow" => "FFFF00",
            "gray" | "grey" => "808080",
            "silver" => "C0C0C0",
            "navy" => "000080",
            _ => return None,
        }
        .to_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_values() {
        let c = Css("position:absolute; margin-left:-12.5pt;width:2in;height:96px;z-index:1");
        assert_eq!(c.get("position"), Some("absolute"));
        assert_eq!(c.size("margin-left"), Some(-12.5));
        assert_eq!(c.size("width"), Some(144.0));
        assert_eq!(c.size("height"), Some(72.0));
        assert_eq!(length("NaNpt"), None);
        assert_eq!(css_color("#fc0 [3207]").as_deref(), Some("FFCC00"));
    }
}
