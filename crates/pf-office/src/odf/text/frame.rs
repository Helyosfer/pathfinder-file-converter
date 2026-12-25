//! Çerçeveler, resimler, metin kutuları, gömülü nesneler ve şekiller → `w:drawing`.

use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::super::shape::{geometry, paint, place, stroke, text_area, unlinked, usual, Rect};
use super::super::style::{Bag, Scope, Style};
use super::super::{base64, chart, len, math, percent, picture, MAX_DEPTH};
use super::{Block, Env, Media, Paper, Place, Writer};
use crate::drawing::MAX_SIDE;
use crate::warning::Warning;
use crate::xml::{parse, NodeExt};
use crate::OfficeError;

pub(super) const EMU: f64 = 12_700.0;
const RECT: &str = "<a:prstGeom prst=\"rect\"/>";

/// Çizimin bağlandığı paragraf.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    pub left: f64,
    pub right: f64,
    /// Paragrafın üst aralığı: ODF konumu onun başından sayar.
    pub before: f64,
    /// Sütunun genişliği.
    pub width: f64,
    pub size: f64,
}

/// Çizim dilindeki karşılık.
pub(super) enum Item {
    /// `pic`, `wsp`, `wgp` … ; `true`: yüksekliği içeriği belirler.
    Shape(String, bool),
    /// Satır içi denklem.
    Math(String),
}

/// Resimle doldurulmuş şeklin zemini.
enum Back {
    /// Dikdörtgen şeklin arkasına konan resimler (`pic`).
    Pictures(String),
    /// Resmin ortalama rengi.
    Tone(String),
}

/// Resmin paketteki yeri ve asıl boyu (punto).
pub(crate) struct Picture {
    pub target: String,
    pub size: Option<(f64, f64)>,
}

impl<'a> Writer<'a> {
    pub(super) fn graphic(&self, n: Node<'a, 'a>, scope: Scope) -> Rc<Style<'a>> {
        self.st
            .resolve("graphic", n.attr("style-name").unwrap_or(""), scope)
    }

    pub(super) fn drawing(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        at: Option<Spot>,
    ) -> Result<String, OfficeError> {
        if self.nest > 8 {
            return Err(OfficeError::Decode);
        }
        self.nest += 1;
        let out = self.anchored(n, env, at);
        self.nest -= 1;
        out
    }

    fn anchored(
        &mut self,
        n: Node<'a, 'a>,
        env: &Env<'a>,
        at: Option<Spot>,
    ) -> Result<String, OfficeError> {
        let gs = self.graphic(n, env.scope);
        let g = &gs.own;
        let spot = at.unwrap_or(Spot {
            left: 0.0,
            right: 0.0,
            before: 0.0,
            width: env.width,
            size: 12.0,
        });
        let anchor = n
            .attr("anchor-type")
            .or(g.get("anchor-type"))
            .unwrap_or("paragraph")
            .to_owned();
        let mut r = self.bounds(n, g, &spot)?;
        let inline = anchor == "as-char";
        let m = g.sides("margin").map(|v| v.clamp(0.0, 300.0));
        // Satır içi nesnenin çevre boşluğu Word'de yoktur; nesne boşluğuyla birlikte grup olur.
        let padded = inline && m.iter().any(|v| *v > 0.1) && n.local() == "frame";
        let (ox, oy) = (r.x, r.y);
        let shift = if padded { (m[3], m[0]) } else { (0.0, 0.0) };
        // Grubun çocukları kendi koordinatlarıyla kalır.
        if n.local() != "g" {
            (r.x, r.y) = shift;
        }
        let item = match self.item(n, &gs, r, env, 0)? {
            None => return Ok(String::new()),
            Some(Item::Math(m)) => return Ok(m),
            Some(Item::Shape(x, grow)) => (x, grow),
        };
        let (mut xml, grow) = item;
        let (mut w, mut h) = (r.w, r.h);
        if padded && !grow {
            (w, h) = (w + m[1] + m[3], h + m[0] + m[2]);
            xml = group(
                "wgp",
                Rect {
                    w,
                    h,
                    ..Default::default()
                },
                (0.0, 0.0),
                &xml,
            );
        }
        let extent = format!(
            "<wp:extent cx=\"{:.0}\" cy=\"{:.0}\"{}/>",
            w * EMU,
            h * EMU,
            if grow { " pfGrow=\"1\"" } else { "" }
        );
        let alt = n
            .kid("desc")
            .or_else(|| n.kid("title"))
            .and_then(|d| d.text())
            .unwrap_or("");
        let graphic = format!(
            "<wp:docPr id=\"{}\" name=\"\" descr=\"{}\"/><a:graphic><a:graphicData>{xml}</a:graphicData></a:graphic>",
            self.count,
            super::super::esc(alt)
        );
        self.count += 1;
        if inline {
            let (share, fixed) = lowered(n, g, spot.size, gs.named.is_some(), false);
            // Büyüyen kutunun boyunu motor bilir: payı ona yüzde olarak söylenir.
            let (low, own) = if grow {
                let d = m.map(|v| (v * EMU).round());
                (
                    fixed,
                    format!(
                        " pfShare=\"{share}\" distT=\"{}\" distR=\"{}\" distB=\"{}\" distL=\"{}\"",
                        d[0], d[1], d[2], d[3]
                    ),
                )
            } else {
                (share * h + fixed, String::new())
            };
            let pos = if low.abs() > 0.05 {
                format!("<w:position w:val=\"{:.2}\"/>", -low * 2.0)
            } else {
                String::new()
            };
            return Ok(format!(
                "<w:r><w:rPr>{pos}</w:rPr><w:drawing><wp:inline{own}>{extent}{graphic}</wp:inline></w:drawing></w:r>"
            ));
        }
        let whole = matches!(env.place, Place::Body | Place::Banner) && self.columns().is_none();
        let (paper, bands) = self.here(env);
        let wrap = g.get("wrap").unwrap_or("parallel");
        let through = wrap == "run-through";
        // Yazının yanından aktığı nesneyi motor yazı alanının tepesinden, yani o sayfanın üst
        // bilgisinin altından sayar; üstünde duranı kâğıdın tepesinden.
        let lift = if through || env.scope != Scope::Body {
            0.0
        } else {
            bands[0]
        };
        let on = Sheet {
            paper,
            bands,
            lift,
            whole,
        };
        let (x, y) = position(g, (ox, oy), (w, h), m, &anchor, on, &spot);
        let behind = through && g.is("run-through", "background");
        let how = match wrap {
            "none" => "<wp:wrapTopAndBottom/>".to_owned(),
            "run-through" => "<wp:wrapNone/>".to_owned(),
            "left" | "right" => format!("<wp:wrapSquare wrapText=\"{wrap}\"/>"),
            "biggest" => "<wp:wrapSquare wrapText=\"largest\"/>".to_owned(),
            _ => "<wp:wrapSquare wrapText=\"bothSides\"/>".to_owned(),
        };
        let d = m.map(|v| (v * EMU).round());
        // Sayfanın altına ya da ortasına dayanan kutu yukarı doğru da büyür.
        let by_page = g.get("vertical-rel").is_some_and(|r| r.starts_with("page"));
        let rise = match g.get("vertical-pos").filter(|_| grow && by_page) {
            Some("bottom") => " pfRise=\"1\"",
            Some("middle") => " pfRise=\"0.5\"",
            _ => "",
        };
        Ok(format!(
            "<w:r><w:drawing><wp:anchor behindDoc=\"{}\" pfStays=\"{}\"{rise} distT=\"{}\" distR=\"{}\" distB=\"{}\" distL=\"{}\">{x}{y}{extent}{how}{graphic}</wp:anchor></w:drawing></w:r>",
            u8::from(behind),
            u8::from(!g.is("flow-with-text", "true")),
            d[0],
            d[1],
            d[2],
            d[3]
        ))
    }

    /// Öğenin yeri ve boyutu; yazılmamış boyut içerikten bulunur.
    pub(super) fn bounds(
        &mut self,
        n: Node<'a, 'a>,
        g: &Bag<'a>,
        spot: &Spot,
    ) -> Result<Rect, OfficeError> {
        let mut r = place(n);
        if n.local() == "g" {
            let b = around(n, 0);
            return Ok(Rect {
                x: b[0],
                y: b[1],
                w: b[2] - b[0],
                h: b[3] - b[1],
                ..Default::default()
            });
        }
        if n.local() != "frame" {
            return Ok(r);
        }
        let text = n.kid("text-box");
        if r.w <= 0.0 {
            let share = n.attr("rel-width").and_then(percent);
            let least = n
                .attr("min-width")
                .or_else(|| text.and_then(|t| t.attr("min-width")))
                .and_then(len);
            // Genişliği içeriğine uyan kutu, içindeki en geniş çizim kadardır.
            let inside = text.map_or(0.0, |t| {
                let edge = g.sides("padding");
                let wide = t
                    .descendants()
                    .filter(|f| f.is_element() && f.local() == "frame")
                    .filter_map(|f| f.attr("width").and_then(len))
                    .fold(0.0, f64::max);
                if wide > 0.0 {
                    wide + edge[1] + edge[3]
                } else {
                    0.0
                }
            });
            r.w = share
                .map(|p| spot.width * p.clamp(0.0, 1.0))
                .unwrap_or_else(|| least.unwrap_or(0.0).max(inside));
        }
        if r.h <= 0.0 {
            r.h = text
                .and_then(|t| t.attr("min-height"))
                .and_then(len)
                .unwrap_or(0.0)
                .clamp(0.0, MAX_SIDE);
        }
        if text.is_none() && (r.w <= 0.0 || r.h <= 0.0) {
            // Boyutsuz resim asıl boyundadır; biri yazılıysa oran korunur.
            let own = self.pictures(n)?.and_then(|p| p.size);
            let (w, h) = own.unwrap_or((72.0, 72.0));
            (r.w, r.h) = match (r.w > 0.0, r.h > 0.0) {
                (true, _) => (r.w, r.w * h / w),
                (_, true) => (r.h * w / h, r.h),
                _ => (w, h),
            };
        }
        if r.w <= 0.0 {
            r.w = spot.width;
        }
        Ok(r)
    }

    /// `r`: kapsayıcısındaki yeri.
    pub(super) fn item(
        &mut self,
        n: Node<'a, 'a>,
        gs: &Rc<Style<'a>>,
        r: Rect,
        env: &Env<'a>,
        depth: usize,
    ) -> Result<Option<Item>, OfficeError> {
        if depth > MAX_DEPTH {
            return Err(OfficeError::Decode);
        }
        let g = &gs.own;
        match n.local() {
            "frame" => {
                if let Some(t) = n.kid("text-box") {
                    let mut env = env.clone();
                    env.shape = self.loose.then(|| (self.count, gs.clone()));
                    self.count += 1;
                    // Biçemi adlı bir biçeme dayanmayan kutu, Writer çerçevesi değil şekildir. Biçemi
                    // hiç bulunmayan ise çerçevedir.
                    let name = n.attr("style-name").unwrap_or("");
                    let known = self.st.node("graphic", name, env.scope).is_some();
                    let drawn = self.loose || known && !gs.based;
                    return self.text_box(n, t, gs, r, &env, drawn).map(Some);
                }
                if let Some(o) = n.kid("object") {
                    if let Some(i) = self.object(o, r)? {
                        return Ok(Some(i));
                    }
                    self.warn.add(Warning::EmbeddedObject);
                } else if ["object-ole", "plugin", "floating-frame", "applet"]
                    .iter()
                    .any(|k| n.kid(k).is_some())
                {
                    self.warn.add(Warning::EmbeddedObject);
                }
                let Some(p) = self.pictures(n)? else {
                    // Çizilemeyen nesnenin yeri boş kalır; yazı kaymaz.
                    return Ok(Some(Item::Shape(blank(r), false)));
                };
                Ok(Some(Item::Shape(self.picture(n, &p, g, r)?, false)))
            }
            "g" => {
                let mut out = String::new();
                for c in n.children().filter(Node::is_element) {
                    if matches!(
                        c.local(),
                        "title" | "desc" | "event-listeners" | "glue-point"
                    ) {
                        continue;
                    }
                    let c = unlinked(c);
                    let own = self.graphic(c, env.scope);
                    let k = if c.local() == "g" {
                        let b = around(c, depth + 1);
                        Rect {
                            x: b[0],
                            y: b[1],
                            w: b[2] - b[0],
                            h: b[3] - b[1],
                            ..Default::default()
                        }
                    } else {
                        place(c)
                    };
                    if let Some(Item::Shape(x, _)) = self.item(c, &own, k, env, depth + 1)? {
                        out += &x;
                    }
                }
                if out.is_empty() {
                    return Ok(None);
                }
                Ok(Some(Item::Shape(group("wgp", r, (r.x, r.y), &out), false)))
            }
            "control" => self.control(n, g, r, env),
            _ => {
                let Some(geo) = geometry(n, r) else {
                    self.warn.add(Warning::Shape);
                    return Ok(Some(Item::Shape(blank(r), false)));
                };
                let open = ["line", "connector", "polyline", "measure"].contains(&n.local());
                let back = if open {
                    None
                } else {
                    self.picture_fill(gs, r, env.scope, &geo)?
                };
                let g = &filled(usual(g, open), back.as_ref());
                let look = paint(&self.st, g, env.scope, true);
                let mut area = text_area(n, r);
                let pad = g.sides("padding");
                for (i, p) in [pad[3], pad[0], pad[1], pad[2]].iter().enumerate() {
                    area[i] += p;
                }
                let anchor = match g.get("textarea-vertical-align") {
                    Some("middle") => "ctr",
                    Some("bottom") => "b",
                    _ => "t",
                };
                let mut inner = self.inside(env, g, r.w - area[0] - area[2]);
                inner.back = g.color("fill-color").filter(|_| g.is("fill", "solid"));
                inner.shape = self.loose.then(|| (self.count, gs.clone()));
                self.count += 1;
                let text = if n.local() == "measure" {
                    // Ölçü çizgisinin yazısı çizilmez.
                    self.warn.add(Warning::Shape);
                    String::new()
                } else {
                    self.content(n, &inner)?
                };
                let own = shape(r, &geo, &look, &text, area, anchor);
                let own = match pointer(n, r) {
                    Some(l) => {
                        let line = super::super::shape::stroke(&self.st, g, env.scope)
                            .replace("</a:ln>", "<a:headEnd type=\"triangle\"/></a:ln>");
                        let line =
                            shape(l, "<a:prstGeom prst=\"line\"/>", &line, "", [0.0; 4], "t");
                        group("wgp", r, (r.x, r.y), &(line + &own))
                    }
                    None => own,
                };
                let own = match back {
                    Some(Back::Pictures(p)) => group("wgp", r, (r.x, r.y), &(p + &own)),
                    _ => own,
                };
                Ok(Some(Item::Shape(own, false)))
            }
        }
    }

    fn inside(&self, env: &Env<'a>, g: &Bag<'a>, width: f64) -> Env<'a> {
        Env {
            place: Place::Box,
            width: width.max(6.0),
            list: None,
            shift: [0.0; 2],
            rtl: super::from_right(g.get("writing-mode"), env.rtl),
            ..env.clone()
        }
    }

    /// Kutunun içindeki bloklar; hiç yazı yoksa boş.
    fn content(&mut self, n: Node<'a, 'a>, env: &Env<'a>) -> Result<String, OfficeError> {
        let gap = std::mem::take(&mut self.gap);
        let brk = std::mem::take(&mut self.break_next);
        let mut blocks = vec![];
        let done = self.blocks(n, env, &mut blocks, 1);
        (self.gap, self.break_next) = (gap, brk);
        done?;
        if blocks.len() == 1 {
            if let Block::Par(p) = &blocks[0] {
                if p.body.is_empty() {
                    return Ok(String::new());
                }
            }
        }
        Ok(super::join(blocks))
    }

    fn text_box(
        &mut self,
        n: Node<'a, 'a>,
        t: Node<'a, 'a>,
        gs: &Style<'a>,
        r: Rect,
        env: &Env<'a>,
        drawn: bool,
    ) -> Result<Item, OfficeError> {
        let spot = Spot {
            left: 0.0,
            right: 0.0,
            before: 0.0,
            width: env.width,
            size: 12.0,
        };
        let link = self.chained(n, env, &spot)?;
        // Boyu içeriğiyle büyüyen kutunun arkasına resim konamaz.
        let sized = n.attr("height").is_some() || link.as_ref().is_some_and(|l| l.goes_on);
        let geo = if sized { RECT } else { "" };
        let picture = self.picture_fill(gs, r, env.scope, geo)?;
        let g = &filled(
            if drawn {
                usual(&gs.own, false)
            } else {
                gs.own.clone()
            },
            picture.as_ref(),
        );
        let (lines, edge) = edges(g, drawn);
        let columns = super::page::columns(gs.columns).filter(|_| !drawn);
        let (count, gap) = columns.unwrap_or((1, 0.0));
        let room = link.as_ref().map_or(r.w - edge[1] - edge[3], |l| l.width);
        let room = (room - gap * (count as f64 - 1.0)) / count as f64;
        let mut inner = self.inside(env, g, room);
        let back = match g.get("fill") {
            Some("none") => None,
            Some("solid") => g.color("fill-color"),
            _ => g.color("background-color"),
        };
        if back.is_some() {
            inner.back = back;
        }
        // Bağlı çerçevelerin yazısı ilkindedir.
        let text = match &link {
            Some(l) if l.index > 0 => String::new(),
            _ => self.content(t, &inner)?,
        };
        let mut look = super::super::shape::fill(&self.st, g, env.scope);
        // Dört kenarı aynı olan çizgi şeklin kendisinindir; değilse çizgiler tek tek konur.
        let same = lines.iter().all(|l| *l == lines[0]);
        let mut extra = String::new();
        if let (true, Some(b)) = (same, &lines[0]) {
            let _ = write!(
                look,
                "<a:ln w=\"{:.0}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>{}</a:ln>",
                b.width * EMU,
                b.color,
                dash(&b.kind)
            );
        } else if drawn {
            look += &stroke(&self.st, g, env.scope);
        } else {
            look.push_str("<a:ln><a:noFill/></a:ln>");
            for (i, b) in lines.iter().enumerate() {
                let Some(b) = b else { continue };
                let half = b.width / 2.0;
                let side = match i {
                    0 => Rect {
                        x: 0.0,
                        y: half,
                        w: r.w,
                        h: 0.0,
                        ..Default::default()
                    },
                    1 => Rect {
                        x: r.w - half,
                        y: 0.0,
                        w: 0.0,
                        h: r.h,
                        ..Default::default()
                    },
                    2 => Rect {
                        x: 0.0,
                        y: r.h - half,
                        w: r.w,
                        h: 0.0,
                        ..Default::default()
                    },
                    _ => Rect {
                        x: half,
                        y: 0.0,
                        w: 0.0,
                        h: r.h,
                        ..Default::default()
                    },
                };
                extra += &shape(
                    Rect { x: side.x + r.x, y: side.y + r.y, ..side },
                    "<a:prstGeom prst=\"line\"/>",
                    &format!("<a:ln w=\"{:.0}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>{}</a:ln>", b.width * EMU, b.color, dash(&b.kind)),
                    "",
                    [0.0; 4],
                    "t",
                );
            }
        }
        let anchor = match g.get("textarea-vertical-align") {
            Some("middle") => "ctr",
            Some("bottom") => "b",
            _ => "t",
        };
        let grow = !sized && extra.is_empty();
        let mut own = shape(
            r,
            RECT,
            &look,
            &text,
            [edge[3], edge[0], edge[1], edge[2]],
            anchor,
        );
        // Boyu sabit çerçeveye sığmayan yazı görünmez, bağlı çerçevede sıradakine geçer; şekilde
        // görünür. Kutunun kendi ayarı sondadır.
        const BODY: &str = "<wps:bodyPr ";
        let mut set = String::new();
        if sized && !drawn {
            set.push_str("pfClip=\"1\" ");
        }
        if let Some(l) = &link {
            let _ = write!(set, "pfChain=\"{}\" ", l.code);
        }
        if let Some((n, gap)) = columns {
            let _ = write!(set, "pfCols=\"{n} {gap:.2}\" ");
        }
        if let Some(at) = own.rfind(BODY).filter(|_| !set.is_empty()) {
            own.insert_str(at + BODY.len(), &set);
        }
        let under = match picture {
            Some(Back::Pictures(p)) => p,
            _ => String::new(),
        };
        Ok(Item::Shape(
            if extra.is_empty() && under.is_empty() {
                own
            } else {
                group("wgp", r, (r.x, r.y), &(under + &own + &extra))
            },
            grow,
        ))
    }

    /// Resim dolgusu (`draw:fill="bitmap"`, `style:background-image`). `geo`: şeklin geometrisi.
    /// Resim dikdörtgenin, elipsin ve çerçevesini aşağı yukarı dolduran şeklin arkasına konur;
    /// ötekilerde ortalama rengi kalır. Taranmış dolgu bildirilir.
    fn picture_fill(
        &mut self,
        s: &Style<'a>,
        r: Rect,
        scope: Scope,
        geo: &str,
    ) -> Result<Option<Back>, OfficeError> {
        let g = &s.own;
        if g.is("fill", "hatch") {
            self.warn.add(Warning::Shape);
        }
        let named = g
            .get("fill-image-name")
            .filter(|_| g.is("fill", "bitmap"))
            .and_then(|n| self.st.node("fill-image", n, scope));
        let plain = matches!(g.get("fill"), None | Some("bitmap"));
        let Some(n) = named.or(s.image.filter(|_| plain)) else {
            return Ok(None);
        };
        let href = n.attr("href").unwrap_or("");
        if href.is_empty() && n.kid("binary-data").is_none() {
            return Ok(None);
        }
        let Some((target, size)) = self.one_picture(n)? else {
            self.warn.add(Warning::UnsupportedImage);
            return Ok(None);
        };
        let mode = g.get("repeat").or(n.attr("repeat")).unwrap_or("repeat");
        // Yuvarlak kenarla yalnız tek parça resim kesilebilir.
        let round = ["\"ellipse\"", "\"roundRect\""]
            .iter()
            .any(|k| geo.contains(k));
        let exact = geo.contains("prst=\"rect\"") || round && mode == "stretch";
        let whole = exact || covered(geo) > 0.85;
        if !exact {
            self.warn.add(Warning::Shape);
        }
        let own = size.unwrap_or((r.w, r.h));
        let side = |k: &str, own: f64| g.len(k).filter(|v| *v > 1.0).unwrap_or(own);
        let one = (
            side("fill-image-width", own.0),
            side("fill-image-height", own.1),
        );
        let at = g
            .get("fill-image-ref-point")
            .or(n.attr("position"))
            .unwrap_or("center");
        let list = if mode == "stretch" {
            vec![(r, [0.0; 4])]
        } else {
            tiles(r, one, at, mode == "no-repeat").unwrap_or_default()
        };
        // Dönmüş şeklin döşemesi her parçayı ayrı döndürürdü.
        if !whole || list.is_empty() || mode != "stretch" && r.turn != 0.0 {
            let data = match n.kid("binary-data").and_then(|b| b.text()) {
                Some(t) => Some(base64(t)),
                None => self.src.read(href)?,
            };
            return Ok(data.and_then(|d| picture::tone(&d)).map(Back::Tone));
        }
        let cut = if round { geo } else { "" };
        let id = self.rels.add("image", &target, false);
        let all = list.iter().map(|(r, c)| part(r, *c, &id, cut));
        Ok(Some(Back::Pictures(all.collect())))
    }

    /// Paketteki resim, bir kez kopyalanır. Pakette olmayan adres kaydedilmez.
    pub(super) fn media_of(&mut self, href: &str) -> Result<Media, OfficeError> {
        if let Some(m) = self.media.get(href) {
            return Ok(m.clone());
        }
        let Some(data) = self.src.read(href)? else {
            return Ok(None);
        };
        self.keep(&data, href)
    }

    /// Resmi pakete koyar; `key` ile yeniden istenince aynısı döner.
    pub(super) fn keep(&mut self, data: &[u8], key: &str) -> Result<Media, OfficeError> {
        if let Some(m) = self.media.get(key) {
            return Ok(m.clone());
        }
        let whole = picture::mended(data);
        let data = whole.as_deref().unwrap_or(data);
        // Açılamayan SVG'nin yanındaki yedek resme sıra gelsin.
        let known = picture::kind(data);
        let known = known.filter(|k| *k != "svg" || picture::size(data).is_some());
        let made = match known {
            Some(ext) => {
                let target = format!("word/media/r{}.{ext}", self.media.len());
                self.pack.file(&target, data)?;
                Some((target, picture::size(data)))
            }
            None => None,
        };
        self.media.insert(key.to_owned(), made.clone());
        Ok(made)
    }

    /// Resimli madde işareti; resim açılamıyorsa `None`.
    pub(super) fn bullet(
        &mut self,
        n: Node<'a, 'a>,
        size: f64,
    ) -> Result<Option<String>, OfficeError> {
        let mut g = Bag::default();
        if let Some(p) = n.kid("list-level-properties") {
            g.read(p);
        }
        let Some((target, own)) = self.one_picture(n)? else {
            return Ok(None);
        };
        let own = own.unwrap_or((size, size));
        let r = Rect {
            w: g.len("width").unwrap_or(own.0).clamp(1.0, 300.0),
            h: g.len("height").unwrap_or(own.1).clamp(1.0, 300.0),
            ..Default::default()
        };
        let id = self.rels.add("image", &target, false);
        // LibreOffice işaretin dört yanında yarım punto boşluk bırakır.
        const EDGE: f64 = 0.5;
        let r = Rect {
            x: EDGE,
            y: EDGE,
            ..r
        };
        let whole = Rect {
            w: r.w + 2.0 * EDGE,
            h: r.h + 2.0 * EDGE,
            ..Default::default()
        };
        let (share, fixed) = lowered(n, &g, size, false, true);
        let low = share * whole.h + fixed;
        self.count += 1;
        let pic = format!(
            "<pic:pic><pic:blipFill><a:blip r:embed=\"{id}\"/></pic:blipFill><pic:spPr>{}</pic:spPr></pic:pic>",
            r.xfrm("xfrm")
        );
        Ok(Some(format!(
            "<w:r><w:rPr><w:position w:val=\"{:.2}\"/></w:rPr><w:drawing><wp:inline><wp:extent cx=\"{:.0}\" cy=\"{:.0}\"/><wp:docPr id=\"{}\" name=\"\"/><a:graphic><a:graphicData>{}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
            -low * 2.0,
            whole.w * EMU,
            whole.h * EMU,
            self.count,
            group("wgp", whole, (0.0, 0.0), &pic)
        )))
    }

    /// Bir resim öğesi: paketteki dosya ya da öğenin içindeki veri.
    fn one_picture(&mut self, i: Node<'a, 'a>) -> Result<Media, OfficeError> {
        let Some(b) = i.kid("binary-data").and_then(|b| b.text()) else {
            return self.media_of(i.attr("href").unwrap_or(""));
        };
        let key = format!("#{}", i.id().get());
        match self.media.get(&key) {
            Some(m) => Ok(m.clone()),
            None => self.keep(&base64(b), &key),
        }
    }

    /// Çerçevedeki resimlerden açılabilen ilki.
    fn pictures(&mut self, n: Node<'a, 'a>) -> Result<Option<Picture>, OfficeError> {
        let mut outside = false;
        let mut any = false;
        for i in n.kids("image") {
            any = true;
            let found = self.one_picture(i)?;
            let href = i.attr("href").unwrap_or("");
            outside |= found.is_none() && !href.is_empty() && !self.media.contains_key(href);
            if let Some((target, size)) = found {
                return Ok(Some(Picture { target, size }));
            }
        }
        if outside {
            self.warn.add(Warning::ExternalImage);
        } else if any {
            self.warn.add(Warning::UnsupportedImage);
        }
        Ok(None)
    }

    /// Saydamlığı ya da renkleri değiştirilmiş resmin öyle çizilmiş kopyası.
    fn toned(&mut self, n: Node<'a, 'a>, g: &Bag<'a>) -> Result<Option<String>, OfficeError> {
        let part = |k: &str| g.get(k).and_then(percent).unwrap_or(0.0);
        let look = picture::Tone {
            opacity: g.get("image-opacity").and_then(percent).unwrap_or(1.0),
            luminance: part("luminance"),
            contrast: part("contrast"),
            mode: match g.get("color-mode") {
                Some("greyscale") => picture::Mode::Grey,
                Some("mono") => picture::Mode::Mono,
                Some("watermark") => picture::Mode::Watermark,
                _ => picture::Mode::Usual,
            },
        };
        if look.usual() {
            return Ok(None);
        }
        for i in n.kids("image") {
            let href = i.attr("href").unwrap_or("");
            let data = match i.kid("binary-data").and_then(|b| b.text()) {
                Some(t) => Some(base64(t)),
                None => self.src.read(href)?,
            };
            if let Some(b) = data.and_then(|d| look.apply(&d)) {
                let key = format!("{href}#{}|{look:?}", i.id().get());
                return Ok(self.keep(&b, &key)?.map(|m| m.0));
            }
        }
        // Çizim (SVG, metafile) olduğu gibi kalır.
        self.warn.add(Warning::Shape);
        Ok(None)
    }

    fn picture(
        &mut self,
        n: Node<'a, 'a>,
        p: &Picture,
        g: &Bag<'a>,
        r: Rect,
    ) -> Result<String, OfficeError> {
        let own = self.toned(n, g)?;
        let target = own.as_deref().unwrap_or(&p.target);
        let id = self.rels.add("image", target, false);
        let lines = g.borders();
        let pad = g.sides("padding");
        let edge = [0, 1, 2, 3].map(|i| pad[i] + lines[i].as_ref().map_or(0.0, |b| b.width));
        let mut crop = String::new();
        if let (Some(c), Some((w, h))) = (g.get("clip"), p.size) {
            // `rect(üst, sağ, alt, sol)`, resmin asıl boyuna göre.
            let v: Vec<f64> = c
                .trim_start_matches("rect(")
                .trim_end_matches(')')
                .split([',', ' '])
                .filter(|s| !s.is_empty())
                .map(|s| len(s).unwrap_or(0.0))
                .collect();
            if let [t, rt, b, l] = v[..] {
                let k = |v: f64, full: f64| (v / full * 1e5).clamp(-95_000.0, 95_000.0);
                if [t, rt, b, l].iter().any(|v| v.abs() > 0.05) {
                    crop = format!(
                        "<a:srcRect l=\"{:.0}\" t=\"{:.0}\" r=\"{:.0}\" b=\"{:.0}\"/>",
                        k(l, w),
                        k(t, h),
                        k(rt, w),
                        k(b, h)
                    );
                }
            }
        }
        let mut inner = Rect {
            x: r.x + edge[3],
            y: r.y + edge[0],
            w: (r.w - edge[1] - edge[3]).max(0.1),
            h: (r.h - edge[0] - edge[2]).max(0.1),
            ..r
        };
        let mirror = g.get("mirror").unwrap_or("none");
        inner.flip = (mirror.contains("horizontal"), mirror.contains("vertical"));
        let pic = |r: Rect, line: &str| {
            format!(
                "<pic:pic><pic:blipFill><a:blip r:embed=\"{id}\"/>{crop}</pic:blipFill><pic:spPr>{}{line}</pic:spPr></pic:pic>",
                r.xfrm("xfrm")
            )
        };
        let framed = lines.iter().any(Option::is_some) || edge.iter().any(|e| *e > 0.05);
        if !framed {
            return Ok(pic(inner, ""));
        }
        let same = lines.iter().all(|l| *l == lines[0]);
        let mut frame = super::super::shape::fill(&self.st, g, Scope::Body);
        match &lines[0] {
            Some(b) if same => {
                let _ = write!(
                    frame,
                    "<a:ln w=\"{:.0}\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>{}</a:ln>",
                    b.width * EMU,
                    b.color,
                    dash(&b.kind)
                );
            }
            _ => frame.push_str("<a:ln><a:noFill/></a:ln>"),
        }
        let back = shape(r, "<a:prstGeom prst=\"rect\"/>", &frame, "", [0.0; 4], "t");
        Ok(group("wgp", r, (r.x, r.y), &(back + &pic(inner, ""))))
    }

    /// Gömülü nesne: grafik çizilir, denklem yazıya döner; ötekiler için `None`.
    fn object(&mut self, o: Node<'a, 'a>, r: Rect) -> Result<Option<Item>, OfficeError> {
        // Düz XML belgede nesne yerindedir.
        if let Some(m) = o.kid("math") {
            return Ok(Some(self.equation(m)));
        }
        if let Some(d) = o.kid("document") {
            let c = d.kid("body").and_then(|b| b.kid("chart"));
            let Some(code) = c.and_then(|_| chart::convert(d, None)) else {
                return Ok(None);
            };
            return self.chart(&code, r).map(Some);
        }
        let href = o.attr("href").unwrap_or("");
        let Some(text) = self.src.object(href, "content.xml")? else {
            return Ok(None);
        };
        // Bozuk nesne belgeyi düşürmez.
        let Ok(doc) = parse(&text) else {
            return Ok(None);
        };
        let root = doc.root_element();
        if root.local() == "math" {
            return Ok(Some(self.equation(root)));
        }
        let styles = self.src.object(href, "styles.xml")?;
        let styles = styles.as_deref().and_then(|t| parse(t).ok());
        let is_chart = root.kid("body").and_then(|b| b.kid("chart")).is_some();
        let code = if is_chart {
            chart::convert(root, styles.as_ref().map(|d| d.root_element()))
        } else {
            None
        };
        match code {
            Some(c) => self.chart(&c, r).map(Some),
            None => Ok(None),
        }
    }

    fn equation(&mut self, m: Node) -> Item {
        Item::Math(format!("<m:oMath>{}</m:oMath>", math::convert(m)))
    }

    fn chart(&mut self, code: &str, r: Rect) -> Result<Item, OfficeError> {
        self.count += 1;
        let target = format!("word/charts/chart{}.xml", self.count);
        self.pack.xml(&target, code)?;
        let id = self.rels.add("chart", &target, false);
        Ok(Item::Shape(
            format!(
                "<wpg:graphicFrame>{}<a:graphic><a:graphicData><c:chart r:id=\"{id}\"/></a:graphicData></a:graphic></wpg:graphicFrame>",
                r.xfrm("xfrm")
            ),
            false,
        ))
    }

    /// Form denetimi: yazısı ya da işareti gösterilir.
    fn control(
        &mut self,
        n: Node<'a, 'a>,
        g: &Bag<'a>,
        r: Rect,
        env: &Env<'a>,
    ) -> Result<Option<Item>, OfficeError> {
        let id = n.attr("control").unwrap_or("");
        let doc = n.document().root_element();
        let form = doc
            .descendants()
            .filter(|f| {
                f.is_element()
                    && f.tag_name()
                        .namespace()
                        .is_some_and(|n| n.contains(":form:"))
            })
            .find(|f| f.attr("id") == Some(id));
        let Some(f) = form else {
            self.warn.add(Warning::EmbeddedObject);
            return Ok(None);
        };
        let _ = g;
        let label = f.attr("label").unwrap_or("");
        let value = f
            .attr("current-value")
            .or_else(|| f.attr("value"))
            .unwrap_or("");
        let on = f.attr("current-state").or_else(|| f.attr("state")) == Some("checked")
            || matches!(
                f.attr("current-selected").or_else(|| f.attr("selected")),
                Some("true")
            );
        let (text, boxed, middle) = match f.local() {
            "checkbox" => (
                format!("{} {label}", if on { '☒' } else { '☐' }),
                false,
                false,
            ),
            "radio" => (
                format!("{} {label}", if on { '◉' } else { '○' }),
                false,
                false,
            ),
            "fixed-text" => (label.to_owned(), false, false),
            "button" => (label.to_owned(), true, true),
            "listbox" | "combobox" => {
                let picked = f
                    .kids("option")
                    .find(|o| o.attr("current-selected") == Some("true"))
                    .and_then(|o| o.attr("label"));
                (picked.unwrap_or(value).to_owned(), true, false)
            }
            "hidden" => return Ok(None),
            _ => (value.to_owned(), true, false),
        };
        let look = if boxed {
            "<a:noFill/><a:ln w=\"6350\"><a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill></a:ln>"
        } else {
            "<a:noFill/><a:ln><a:noFill/></a:ln>"
        };
        let _ = env;
        let body = format!(
            "<w:p><w:pPr><w:jc w:val=\"{}\"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii=\"Liberation Sans\"/><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
            if middle { "center" } else { "left" },
            super::super::esc(&text)
        );
        Ok(Some(Item::Shape(
            shape(
                r,
                "<a:prstGeom prst=\"rect\"/>",
                look,
                if text.trim().is_empty() { "" } else { &body },
                [2.0, 0.0, 2.0, 0.0],
                "ctr",
            ),
            false,
        )))
    }
}

/// Resim dolgusunun biçemdeki yerine geçen dolgu.
fn filled<'a>(mut g: Bag<'a>, back: Option<&Back>) -> Bag<'a> {
    match back {
        Some(Back::Tone(c)) => {
            g.set("fill", "solid");
            g.set("fill-color", format!("#{c}"));
        }
        // Açılamayan resmin yerine başka bir renk konmaz.
        None if g.is("fill", "bitmap") => {
            g.set("fill", "none");
            g.remove("background-color");
        }
        Some(Back::Pictures(_)) => {
            g.set("fill", "none");
            g.remove("background-color");
        }
        None => {}
    }
    g
}

/// Serbest şeklin, çerçevesinin ne kadarını doldurduğu (eğrilerin denetim noktalarıyla, kabaca).
/// Birden çok parçalı ya da yolu bilinmeyen şekilde 0.
fn covered(geo: &str) -> f64 {
    let number = |t: &str, k: &str| -> Option<f64> {
        let at = t.find(k)? + k.len();
        t[at..].split('"').next()?.parse().ok()
    };
    if geo.matches("<a:moveTo>").count() != 1 {
        return 0.0;
    }
    let points: Vec<(f64, f64)> = geo
        .split("<a:pt ")
        .skip(1)
        .filter_map(|p| Some((number(p, "x=\"")?, number(p, "y=\"")?)))
        .collect();
    let twice: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum();
    let full = number(geo, " w=\"").zip(number(geo, " h=\""));
    full.map_or(0.0, |(w, h)| twice.abs() / 2.0 / (w * h).max(1e-9))
}

/// `r`yi `one` boyundaki parçalarla döşer: parçanın yeri ve kırpılan payları (sol, üst, sağ, alt).
/// `at`: ilk parçanın yaslandığı yer; `single`: yalnız o parça. Parça çoksa `None`.
pub(super) fn tiles(
    r: Rect,
    one: (f64, f64),
    at: &str,
    single: bool,
) -> Option<Vec<(Rect, [f64; 4])>> {
    let line = |full: f64, one: f64, low: &str, high: &str| -> Option<Vec<(f64, f64, f64, f64)>> {
        let first = if at.contains(low) {
            0.0
        } else if at.contains(high) {
            full - one
        } else {
            (full - one) / 2.0
        };
        let before = if single {
            0.0
        } else {
            (first / one).ceil().max(0.0)
        };
        let start = first - before * one;
        let count = if single {
            1.0
        } else {
            ((full - start) / one).ceil()
        };
        // `NaN` ve sonsuz da elenir.
        if !(1.0..=400.0).contains(&count) {
            return None;
        }
        let part = |i: usize| {
            let from = start + i as f64 * one;
            let (a, b) = (from.max(0.0), (from + one).min(full));
            (a, b - a, (a - from) / one, (from + one - b) / one)
        };
        Some(
            (0..count as usize)
                .map(part)
                .filter(|p| p.1 > 0.05)
                .collect(),
        )
    };
    let xs = line(r.w, one.0, "left", "right")?;
    let ys = line(r.h, one.1, "top", "bottom")?;
    if xs.len() * ys.len() > 400 {
        return None;
    }
    let mut out = vec![];
    for y in &ys {
        for x in &xs {
            let at = Rect {
                x: r.x + x.0,
                y: r.y + y.0,
                w: x.1,
                h: y.1,
                ..Default::default()
            };
            out.push((at, [x.2, y.2, x.3, y.3]));
        }
    }
    Some(out)
}

/// Grubun kapladığı alan.
pub(super) fn around(n: Node, depth: usize) -> [f64; 4] {
    let mut b: Option<[f64; 4]> = None;
    for c in n.children().filter(Node::is_element) {
        let k = match c.local() {
            "title" | "desc" | "event-listeners" | "glue-point" => continue,
            "g" if depth < 8 => around(c, depth + 1),
            "g" => continue,
            "a" => around(c, depth + 1),
            _ => place(c).bounds(),
        };
        b = Some(match b {
            None => k,
            Some(b) => [
                b[0].min(k[0]),
                b[1].min(k[1]),
                b[2].max(k[2]),
                b[3].max(k[3]),
            ],
        });
    }
    b.unwrap_or_default()
}

/// Açıklama kutusunun gösterdiği noktadan kutuya giden çizgi.
fn pointer(n: Node, r: Rect) -> Option<Rect> {
    let at = |k: &str| n.attr(k).and_then(len);
    let (x, y) = (r.x + at("caption-point-x")?, r.y + at("caption-point-y")?);
    let side = r.y + (r.h / 2.0).min(10.0);
    let to = if x < r.x {
        (r.x, side)
    } else if x > r.x + r.w {
        (r.x + r.w, side)
    } else if y < r.y {
        (x, r.y)
    } else if y > r.y + r.h {
        (x, r.y + r.h)
    } else {
        return None;
    };
    Some(Rect {
        x: x.min(to.0),
        y: y.min(to.1),
        w: (to.0 - x).abs(),
        h: (to.1 - y).abs(),
        flip: (to.0 < x, to.1 < y),
        ..Default::default()
    })
}

/// `wps:wsp`. `area`: yazının sol, üst, sağ, alt boşluğu.
pub(super) fn shape(
    r: Rect,
    geo: &str,
    look: &str,
    text: &str,
    area: [f64; 4],
    anchor: &str,
) -> String {
    let text = if text.is_empty() {
        String::new()
    } else {
        format!("<wps:txbx><w:txbxContent>{text}</w:txbxContent></wps:txbx>")
    };
    let [l, t, rt, b] = area.map(|v| (v * EMU).round());
    format!(
        "<wps:wsp><wps:spPr>{}{geo}{look}</wps:spPr>{text}<wps:bodyPr lIns=\"{l}\" tIns=\"{t}\" rIns=\"{rt}\" bIns=\"{b}\" anchor=\"{anchor}\"/></wps:wsp>",
        r.xfrm("xfrm")
    )
}

/// Çerçevenin kenar çizgileri ve yazının dört kenardan uzaklığı.
type Edges = ([Option<super::super::style::Border>; 4], [f64; 4]);

pub(super) fn edges(g: &Bag, drawn: bool) -> Edges {
    let lines = if drawn {
        Default::default()
    } else {
        g.borders()
    };
    let pad = g.sides("padding");
    let edge = [0, 1, 2, 3].map(|i| pad[i] + lines[i].as_ref().map_or(0.0, |b| b.width));
    (lines, edge)
}

/// Aynı resmin parçaları (sayfa zemini) ve kırpılan payları; ilişki numarası sonradan yazılır.
pub(super) fn pictures(list: &[(Rect, [f64; 4])], page: Rect) -> String {
    let all: String = list.iter().map(|(r, cut)| part(r, *cut, "", "")).collect();
    group("wgp", page, (0.0, 0.0), &all)
}

/// Bir resim parçası; `cut`: sol, üst, sağ, alt kırpma payı, `geo`: kesildiği şekil.
fn part(r: &Rect, cut: [f64; 4], id: &str, geo: &str) -> String {
    let [l, t, rt, b] = cut.map(|v| (v * 1e5).round());
    format!(
        "<pic:pic><pic:blipFill><a:blip r:embed=\"{id}\"/><a:srcRect l=\"{l}\" t=\"{t}\" r=\"{rt}\" b=\"{b}\"/></pic:blipFill><pic:spPr>{}{geo}</pic:spPr></pic:pic>",
        r.xfrm("xfrm")
    )
}

fn blank(r: Rect) -> String {
    shape(
        r,
        "<a:prstGeom prst=\"rect\"/>",
        "<a:noFill/><a:ln><a:noFill/></a:ln>",
        "",
        [0.0; 4],
        "t",
    )
}

/// Çocukları `origin`den sayılan grup.
pub(super) fn group(tag: &str, r: Rect, origin: (f64, f64), inner: &str) -> String {
    let e = |v: f64| (v * EMU).round();
    format!(
        "<wpg:{tag}><wpg:grpSpPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/><a:chOff x=\"{}\" y=\"{}\"/><a:chExt cx=\"{}\" cy=\"{}\"/></a:xfrm></wpg:grpSpPr>{inner}</wpg:{tag}>",
        e(r.x), e(r.y), e(r.w), e(r.h), e(origin.0), e(origin.1), e(r.w), e(r.h)
    )
}

fn dash(kind: &str) -> &'static str {
    match kind {
        "dotted" => "<a:prstDash val=\"sysDot\"/>",
        k if k.contains("dash") => "<a:prstDash val=\"dash\"/>",
        _ => "",
    }
}

/// Satır içi nesnenin alt kenarı taban çizgisinin ne kadar altında: yüksekliğinin payı ve punto.
/// `based`: biçemi belgede tanımlı bir biçeme dayanıyor. Öyleyse düşey yeri yazılmamış nesne
/// `svg:y`de durur; değilse LibreOffice'in kendi "Graphics" biçemi gibi satırın üstündedir.
/// `sign`: madde imi; `char` yalnız onda harfe göredir, nesnede taban çizgisi sayılır.
fn lowered(n: Node, g: &Bag, size: f64, based: bool, sign: bool) -> (f64, f64) {
    let unsaid = if based && g.get("vertical-rel").is_none() {
        "from-top"
    } else {
        "top"
    };
    let rel = g
        .get("vertical-rel")
        .filter(|r| sign || *r != "char")
        .unwrap_or("baseline");
    let y = n.attr("y").and_then(len);
    match (g.get("vertical-pos").unwrap_or(unsaid), rel) {
        ("from-top", _) => (1.0, y.unwrap_or(0.0)),
        ("middle", "baseline") => (0.5, 0.0),
        ("middle", _) => (0.5, -size * 0.36),
        ("bottom", "baseline") => (1.0, 0.0),
        ("bottom", _) => (0.0, size * 0.22),
        ("top", "text" | "char" | "line") => (1.0, -size * 0.93),
        ("below", _) => (1.0, 0.0),
        _ => (0.0, 0.0),
    }
}

/// Nesnenin durduğu sayfa.
struct Sheet {
    paper: Paper,
    /// Üst ve alt bilgi alanlarının yüksekliği.
    bands: [f64; 2],
    /// Motora verilen yerden düşülen uzaklık.
    lift: f64,
    /// Paragraf sayfanın yazı alanı kadar geniştir; nesne LibreOffice'teki gibi kâğıtta tutulur.
    whole: bool,
}

/// `wp:positionH` ve `wp:positionV`.
fn position(
    g: &Bag,
    (x, y): (f64, f64),
    (w, h): (f64, f64),
    m: [f64; 4],
    anchor: &str,
    on: Sheet,
    s: &Spot,
) -> (String, String) {
    let paper = on.paper;
    let page = anchor == "page";
    let rel = |k: &str| {
        g.get(k)
            .unwrap_or(if page { "page" } else { "paragraph" })
            .to_owned()
    };
    let (rx, ry) = (rel("horizontal-rel"), rel("vertical-rel"));
    let [mt, mr, mb, ml] = paper.margins;
    let (from, start, room) = match rx.as_str() {
        "page" => ("page", 0.0, paper.size.0),
        "page-content" => ("page", ml, paper.width()),
        "page-start-margin" => ("page", 0.0, ml),
        "page-end-margin" => ("page", paper.size.0 - mr, mr),
        "paragraph-content" | "frame-content" | "char" => {
            ("column", s.left, s.width - s.left - s.right)
        }
        "paragraph-start-margin" | "frame-start-margin" => ("column", 0.0, s.left),
        "paragraph-end-margin" | "frame-end-margin" => ("column", s.width - s.right, s.right),
        _ => ("column", 0.0, s.width),
    };
    let dx = match g.get("horizontal-pos").unwrap_or("from-left") {
        "left" | "inside" => m[3],
        "center" => (room - w - m[1] - m[3]) / 2.0 + m[3],
        "right" | "outside" => room - w - m[1],
        _ => x,
    };
    let [head, foot] = on.bands;
    let (vfrom, top, tall) = match ry.as_str() {
        "page" => ("page", 0.0, paper.size.1),
        "page-content" => ("page", mt + head, paper.size.1 - mt - mb - head - foot),
        "paragraph-content" | "frame-content" | "line" | "baseline" | "text" => {
            ("paragraph", 0.0, 0.0)
        }
        "char" => ("paragraph", s.size * 1.15, 0.0),
        _ => ("paragraph", -s.before, 0.0),
    };
    let dy = match g.get("vertical-pos").unwrap_or("from-top") {
        "top" => m[0],
        "middle" if tall > 0.0 => (tall - h) / 2.0,
        "bottom" if tall > 0.0 => tall - h - m[2],
        "middle" | "bottom" | "below" => 0.0,
        _ => y,
    };
    let (mut px, mut py) = (start + dx, top + dy);
    if on.whole {
        let edge = if from == "page" { 0.0 } else { ml };
        px = px.min(paper.size.0 - edge - w).max(-edge);
        if vfrom == "page" {
            py = py.min(paper.size.1 - h).max(0.0);
        }
    }
    if vfrom == "page" {
        py -= on.lift;
    }
    let at = |tag: &str, from: &str, v: f64| {
        format!(
            "<wp:position{tag} relativeFrom=\"{from}\"><wp:posOffset>{:.0}</wp:posOffset></wp:position{tag}>",
            v * EMU
        )
    };
    (at("H", from, px), at("V", vfrom, py))
}
