//! Şekiller: çerçeve, grup, biçem ve çizgiler; şekil içi yazının eski, sade biçimi.

use std::fmt::Write;

use roxmltree::Node;

use super::color::{color, fill, lines, End, Fill, Rgba, Stroke, Tip};
use super::geometry::{self, components, Dot, Geometry, Path, Shade, Step};
use super::{emu, Kit, Type};
use crate::faces::own_box;
use crate::typeset::{map_font, pt};
use crate::xml::{kids_of, parse, real, NodeExt};

/// Bir şeklin çerçevesi: konum, boyut, dönüş (derece) ve ayna.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub turn: f64,
    pub flip: (bool, bool),
}

impl Frame {
    /// `a:xfrm`.
    pub fn read(n: Node) -> Option<Frame> {
        let (off, ext) = (n.kid("off"), n.kid("ext")?);
        let on = |k: &str| matches!(n.attr(k), Some("1" | "true"));
        Some(Frame {
            x: emu(off.and_then(|o| o.attr("x"))).unwrap_or(0.0),
            y: emu(off.and_then(|o| o.attr("y"))).unwrap_or(0.0),
            w: emu(ext.attr("cx")).unwrap_or(0.0).clamp(0.0, 5000.0),
            h: emu(ext.attr("cy")).unwrap_or(0.0).clamp(0.0, 5000.0),
            turn: n.attr("rot").and_then(real).unwrap_or(0.0) / 60_000.0,
            flip: (on("flipH"), on("flipV")),
        })
    }

    /// Kodu çerçevenin yerine, dönüşüyle koyar.
    pub fn place(&self, body: &str) -> String {
        let mut b = format!(
            "block(width: {}, height: {})[{body}]",
            pt(self.w),
            pt(self.h)
        );
        if self.turn.rem_euclid(360.0) != 0.0 {
            b = turned(self.turn, self.w, self.h, &b);
        }
        format!(
            "#place(top + left, dx: {}, dy: {}, {b})",
            pt(self.x),
            pt(self.y)
        )
    }
}

/// Kodu kendi ortasında döndürür. Motor kapsayıcıdan geniş içeriğin boyunu kapsayıcınınki sayar ve
/// dönüş merkezi kayar; bu yüzden aynı boyda bir kap içine alınır.
pub(crate) fn turned(deg: f64, w: f64, h: f64, code: &str) -> String {
    format!(
        "block(width: {}, height: {}, rotate({deg:.2}deg, {code}))",
        pt(w),
        pt(h)
    )
}

/// Grubun iç koordinatlarını dışarıya çevirir (`chOff`/`chExt` → `off`/`ext`); grup aynalıysa
/// içindekiler de aynalanır.
pub(crate) fn group_map(xfrm: Option<Node>, outer: Frame) -> impl Fn(Frame) -> Frame {
    let get = |k: &str, a: &str| emu(xfrm.and_then(|x| x.kid(k)).and_then(|n| n.attr(a)));
    let (cx, cy) = (
        get("chOff", "x").unwrap_or(0.0),
        get("chOff", "y").unwrap_or(0.0),
    );
    let (cw, ch) = (
        get("chExt", "cx").unwrap_or(outer.w),
        get("chExt", "cy").unwrap_or(outer.h),
    );
    let kx = if cw > 0.0 { outer.w / cw } else { 1.0 };
    let ky = if ch > 0.0 { outer.h / ch } else { 1.0 };
    move |f| {
        // Yan yatmış şeklin eni grubun yüksekliğiyle büyür.
        let side = (45.0..135.0).contains(&f.turn.rem_euclid(180.0));
        let (sx, sy) = if side { (ky, kx) } else { (kx, ky) };
        let (w, h) = ((f.w * sx).clamp(0.0, 5000.0), (f.h * sy).clamp(0.0, 5000.0));
        let mid = ((f.x + f.w / 2.0 - cx) * kx, (f.y + f.h / 2.0 - cy) * ky);
        let mut out = Frame {
            x: outer.x + mid.0 - w / 2.0,
            y: outer.y + mid.1 - h / 2.0,
            w,
            h,
            ..f
        };
        if outer.flip.0 {
            out.x = 2.0 * outer.x + outer.w - out.x - w;
            out.flip.0 = !out.flip.0;
            out.turn = -out.turn;
        }
        if outer.flip.1 {
            out.y = 2.0 * outer.y + outer.h - out.y - h;
            out.flip.1 = !out.flip.1;
            out.turn = -out.turn;
        }
        out
    }
}

/// Şeklin boyası, çizgisi ve biçemden gelen yazı rengi.
pub(crate) struct Look {
    pub fill: Fill,
    pub line: Option<Stroke>,
    pub text: Option<Rgba>,
}

pub(crate) fn look(sp: Node, kit: Kit) -> Look {
    look_over(sp, &[], kit)
}

/// Biçemin gösterdiği tema biçimi (`fillRef`, `lnRef`, `effectRef`): numarası ve kendisi. Sıfır "yok"tur.
pub(crate) fn reference<'x>(n: Node<'x, 'x>, key: &str) -> Option<(usize, Node<'x, 'x>)> {
    let r = n.kid("style")?.kid(key)?;
    let i = r.attr("idx")?.parse().ok()?;
    (i > 0).then_some((i, r))
}

fn props<'x>(n: Node<'x, 'x>) -> Option<Node<'x, 'x>> {
    n.kid("spPr").or_else(|| n.kid("grpSpPr"))
}

/// `under`: şeklin yerini tuttuğu düzen ve ana slayt şekilleri, yakından uzağa. Her katmanda önce
/// yazılı olana, sonra biçeme bakılır: slayttaki yer tutucuya verilen hazır biçem, ana slaydın
/// "dolgusuz" demesinden üstündür.
pub(crate) fn look_over<'x>(sp: Node<'x, 'x>, under: &[Node<'x, 'x>], kit: Kit) -> Look {
    let p = kit.palette;
    let all = || std::iter::once(sp).chain(under.iter().copied());
    let styled = |r: Node| {
        let c = color(r, p, None);
        let idx = r.attr("idx").and_then(|i| i.parse().ok()).unwrap_or(0);
        match p.art.fill(idx).and_then(|t| parse(t).ok()) {
            Some(d) => match fill(d.root_element(), p, c.as_ref()) {
                Fill::Unset => Fill::None,
                f => f,
            },
            // Teması olmayan belgede biçem yalnız rengi söyler.
            None => c.map_or(Fill::None, |c| Fill::Paint(c.code())),
        }
    };
    let paint = all().find_map(|n| {
        let own = props(n).map(|n| fill(n, p, None));
        own.filter(|f| *f != Fill::Unset)
            .or_else(|| reference(n, "fillRef").map(|r| styled(r.1)))
    });
    // Çizginin söylenmeyen yanları bir alt katmandan gelir; biçemi olan katmanda tema her şeyi söyler.
    let mut own: Vec<Option<Node>> = vec![];
    let mut theme = None;
    for n in all() {
        own.push(props(n).and_then(|p| p.kid("ln")));
        theme = reference(n, "lnRef");
        if theme.is_some() {
            break;
        }
    }
    let line = match theme {
        Some((i, r)) => {
            let c = color(r, p, None);
            let doc = p.art.line(i).and_then(|t| parse(t).ok());
            let base = match (&doc, &c) {
                (None, Some(c)) => Some(([0.5, 1.0, 1.5][(i - 1).min(2)], c.code())),
                _ => None,
            };
            let mut own = own.clone();
            own.extend(doc.as_ref().map(|d| d.root_element().kid("ln")));
            lines(&own, p, base, c.as_ref())
        }
        None => lines(&own, p, None, None),
    };
    let text = all()
        .find_map(|n| n.kid("style"))
        .and_then(|s| s.kid("fontRef"));
    Look {
        fill: paint.unwrap_or(Fill::None),
        line,
        text: text.and_then(|r| color(r, p, None)),
    }
}

/// Şeklin çizgileri ve yazı alanı, aynasıyla; ikinci değer şeklin tanınıp tanınmadığıdır.
pub(crate) fn geometry(props: Option<Node>, f: Frame) -> (Geometry, bool) {
    let (w, h) = (f.w, f.h);
    let mut known = true;
    let mut g = if let Some(c) = props.and_then(|p| p.kid("custGeom")) {
        geometry::custom(c, w, h)
    } else {
        let geom = props.and_then(|p| p.kid("prstGeom"));
        let name = geom.and_then(|g| g.attr("prst")).unwrap_or("rect");
        let adjust: Vec<(&str, &str)> = kids_of(geom.and_then(|g| g.kid("avLst")), "gd")
            .filter_map(|g| Some((g.attr("name")?, g.attr("fmla")?)))
            .collect();
        // Word'ün düz metin kutusu.
        let name = if name == "textBox" { "rect" } else { name };
        geometry::preset(name, &adjust, w, h).unwrap_or_else(|| {
            known = false;
            geometry::preset("rect", &[], w, h).expect("dikdörtgen tabloda var")
        })
    };
    g.flip(f.flip, w, h);
    (g, known)
}

/// Bir şeklin dış çizgisi, çerçevesinin köşesinden. Bilinmeyen geometri dikdörtgen çizilir; ikinci
/// değer şeklin tanınıp tanınmadığıdır.
pub(crate) fn outline(sp: Node, f: Frame, look: &Look) -> (String, bool) {
    let props = sp.kid("spPr");
    let name = props
        .and_then(|p| p.kid("prstGeom"))
        .and_then(|g| g.attr("prst"));
    let (g, known) = geometry(props, f);
    (draw(&g, f, name, look), known)
}

/// `name`: hazır şeklin adı; dikdörtgen ve elips kısa yoldan yazılır.
pub(crate) fn draw(g: &Geometry, f: Frame, name: Option<&str>, look: &Look) -> String {
    let paint = look.fill.paint().unwrap_or("none");
    let line = look.line.as_ref();
    let stroke = line.map_or("none", |l| l.code.as_str());
    if paint == "none" && line.is_none() {
        return String::new();
    }
    if let Some(under) = super::color::ground(paint) {
        let look = |fill: &str, line: Option<Stroke>| Look {
            fill: Fill::Paint(fill.to_owned()),
            line,
            text: None,
        };
        let plain = paint.replace(&format!("/*zemin {under}*/ "), "");
        return draw(g, f, name, &look(under, None))
            + &draw(g, f, name, &look(&plain, line.cloned()));
    }
    if let Some(kind @ ("rect" | "ellipse")) = name {
        return format!(
            "#place(top + left, {kind}(width: {}, height: {}, fill: {paint}, stroke: {stroke}))",
            pt(f.w),
            pt(f.h)
        );
    }
    let mut out = String::new();
    for p in &g.paths {
        path(p, paint, line, &mut out);
    }
    out
}

fn path(p: &Path, paint: &str, line: Option<&Stroke>, out: &mut String) {
    let mut put = |fill: &str, stroke: &str, steps: &[Step]| {
        // Kesişen halkaların ortası boş kalır.
        let holes = steps.iter().filter(|s| matches!(s, Step::Move(_))).count() > 1;
        let rule = if holes && fill != "none" {
            ", fill-rule: \"even-odd\""
        } else {
            ""
        };
        let _ = write!(
            out,
            "#place(top + left, curve(fill: {fill}, stroke: {stroke}{rule}{}))",
            components(steps)
        );
    };
    let line = line.filter(|_| p.stroke);
    let ends = line.map_or([None; 2], |l| l.ends);
    let open = !matches!(p.steps.last(), Some(Step::Close) | None);
    let tipped = open && ends.iter().any(Option::is_some);
    let stroke = line.map_or("none", |l| l.code.as_str());
    let over = match p.fill {
        Shade::Mixed(k) if paint != "none" => {
            let tone = if k > 0.0 { "white" } else { "black" };
            Some(format!(
                "{tone}.transparentize({:.0}%)",
                (1.0 - k.abs()) * 100.0
            ))
        }
        _ => None,
    };
    let fill = if p.fill == Shade::None { "none" } else { paint };
    let late = over.is_some() || tipped;
    if fill != "none" || !late {
        if fill == "none" && stroke == "none" {
            return;
        }
        put(fill, if late { "none" } else { stroke }, &p.steps);
    }
    if let Some(o) = &over {
        put(o, if tipped { "none" } else { stroke }, &p.steps);
    }
    let Some(l) = line.filter(|_| tipped) else {
        return;
    };
    let mut steps = p.steps.clone();
    let heads = tips(&mut steps, l);
    put("none", stroke, &steps);
    out.push_str(&heads);
}

/// Açık yolun iki ucuna ok koyar; çizgi okun içinde biter.
fn tips(steps: &mut [Step], l: &Stroke) -> String {
    let mut out = String::new();
    let point = |s: &Step| match s {
        Step::Move(d) | Step::Line(d) | Step::Cubic(_, _, d) => Some(*d),
        Step::Close => None,
    };
    let far = |a: Dot, b: Dot| (a.0 - b.0).hypot(a.1 - b.1) > 0.01;
    let all: Vec<Dot> = steps.iter().filter_map(point).collect();
    let (Some(first), Some(last)) = (all.first().copied(), all.last().copied()) else {
        return out;
    };
    if let Some(e) = l.ends[1] {
        let from = match steps.last() {
            Some(Step::Cubic(_, b, d)) if far(*b, *d) => Some(*b),
            _ => all.iter().rev().copied().find(|d| far(*d, last)),
        };
        if let Some(from) = from {
            let back = tip(e, last, from, l, &mut out);
            if let Some(Step::Move(d) | Step::Line(d) | Step::Cubic(_, _, d)) = steps.last_mut() {
                *d = back;
            }
        }
    }
    if let Some(e) = l.ends[0] {
        let to = match steps.get(1) {
            Some(Step::Cubic(a, ..)) if far(*a, first) => Some(*a),
            _ => all.iter().copied().find(|d| far(*d, first)),
        };
        if let Some(to) = to {
            let back = tip(e, first, to, l, &mut out);
            if let Some(Step::Move(d)) = steps.first_mut() {
                *d = back;
            }
        }
    }
    out
}

/// Tek ok ucu; çizginin biteceği yeri döndürür.
fn tip(e: End, at: Dot, from: Dot, l: &Stroke, out: &mut String) -> Dot {
    let (dx, dy) = (at.0 - from.0, at.1 - from.1);
    let len = dx.hypot(dy);
    let (ux, uy) = (dx / len, dy / len);
    // İnce çizginin oku da görünecek boydadır.
    let base = l.width.max(2.0);
    let (long, half) = (e.long * base, e.wide * base / 2.0);
    let on = |back: f64, side: f64| (at.0 - ux * back - uy * side, at.1 - uy * back + ux * side);
    let show = |d: Dot| format!("({}, {})", pt(d.0), pt(d.1));
    let mut poly = |dots: &[Dot]| {
        let list: Vec<String> = dots.iter().map(|d| show(*d)).collect();
        let _ = write!(
            out,
            "#place(top + left, polygon(fill: {}, stroke: none, {}))",
            l.paint,
            list.join(", ")
        );
    };
    // Çizgi okundan kısa olsa da ters dönmez.
    let stop = |back: f64| on(back.min(len * 0.95), 0.0);
    match e.kind {
        Tip::Triangle => {
            poly(&[at, on(long, half), on(long, -half)]);
            stop(long * 0.9)
        }
        Tip::Stealth => {
            poly(&[at, on(long, half), on(long * 0.6, 0.0), on(long, -half)]);
            stop(long * 0.6)
        }
        Tip::Diamond => {
            poly(&[
                on(-long / 2.0, 0.0),
                on(0.0, half),
                on(long / 2.0, 0.0),
                on(0.0, -half),
            ]);
            at
        }
        Tip::Oval => {
            let dots: Vec<Dot> = (0..24)
                .map(|i| {
                    let a = f64::from(i) * std::f64::consts::PI / 12.0;
                    on(long / 2.0 * a.cos(), half * a.sin())
                })
                .collect();
            poly(&dots);
            at
        }
        Tip::Open => {
            let _ = write!(
                out,
                "#place(top + left, curve(fill: none, stroke: (thickness: {}, paint: {}, cap: \"round\", join: \"miter\"), curve.move({}), curve.line({}), curve.line({})))",
                pt(l.width),
                l.paint,
                show(on(long, half)),
                show(at),
                show(on(long, -half))
            );
            stop(l.width)
        }
    }
}

/// Şeklin yazı alanı: sol, üst, sağ, alt boşluk.
pub(crate) fn insets(body: Option<Node>) -> [f64; 4] {
    let get = |k: &str, d: f64| {
        emu(body.and_then(|b| b.attr(k)))
            .unwrap_or(d)
            .clamp(0.0, 500.0)
    };
    [
        get("lIns", 7.2),
        get("tIns", 3.6),
        get("rIns", 7.2),
        get("bIns", 3.6),
    ]
}

/// `a:txBody`: şekil ve grafik yazısı.
pub(crate) fn text_body(t: Node, f: Frame, base: &Type, kit: Kit) -> Option<String> {
    let body = t.kid("bodyPr");
    let mut out = String::new();
    let mut any = false;
    for p in t.kids("p") {
        let props = p.kid("pPr");
        let mut own = base.clone();
        if let Some(d) = props.and_then(|p| p.kid("defRPr")) {
            restyle(&mut own, d, kit);
        }
        let mut line = String::new();
        // Satır aralığı: yazı tipinin kendi satırına oranla.
        let pitch = props
            .and_then(|p| p.kid("lnSpc"))
            .and_then(|l| l.kid("spcPct"))
            .and_then(|v| v.attr("val"))
            .and_then(real)
            .map_or(1.0, |v| (v / 100_000.0).clamp(0.2, 5.0));
        for r in p.children().filter(Node::is_element) {
            let mut ty = own.clone();
            if let Some(rp) = r.kid("rPr") {
                restyle(&mut ty, rp, kit);
            }
            match r.local() {
                "r" | "fld" => {
                    let text = r.kid("t").and_then(|t| t.text()).unwrap_or("");
                    if !text.is_empty() {
                        any = true;
                        let mut c = ty.code(text, kit.fonts);
                        if r.kid("rPr")
                            .and_then(|p| p.attr("u"))
                            .is_some_and(|u| u != "none")
                        {
                            c = format!("underline({c})");
                        }
                        let _ = write!(line, "#{}", lined(&ty, kit, pitch, &c));
                    }
                }
                "br" => line.push_str("#linebreak()"),
                _ => {}
            }
        }
        if line.is_empty() {
            if let Some(e) = p.kid("endParaRPr") {
                restyle(&mut own, e, kit);
            }
            let c = own.code("\u{200b}", kit.fonts);
            line = format!("#{}", lined(&own, kit, pitch, &c));
        }
        let align = match props.and_then(|p| p.attr("algn")) {
            Some("ctr") => "center",
            Some("r") => "right",
            _ => "left",
        };
        let _ = write!(
            out,
            "#block(width: 100%, above: 0pt, below: 0pt, align({align})[{line}])"
        );
    }
    if !any {
        return None;
    }
    let anchor = match body.and_then(|b| b.attr("anchor")) {
        Some("ctr") => "horizon",
        Some("b") => "bottom",
        _ => "top",
    };
    let [l, t, r, b] = insets(body);
    let (w, h) = ((f.w - l - r).max(1.0), (f.h - t - b).max(1.0));
    // Yazı sütunları: biri kutunun dibine varınca yazı sonrakine geçer.
    let number = |k: &str| body.and_then(|b| b.attr(k)).and_then(real);
    let columns = number("numCol").map_or(1, |n| n.clamp(1.0, 16.0) as usize);
    let out = if columns > 1 {
        let gap = number("spcCol").map_or(0.0, |v| (v / 12_700.0).clamp(0.0, 1000.0));
        format!(
            "#block(width: 100%, height: 100%, columns({columns}, gutter: {})[{out}])",
            pt(gap)
        )
    } else {
        out
    };
    let out = format!("#set par(leading: 0pt);{out}");
    let turn = match body.and_then(|b| b.attr("vert")) {
        Some("vert270") => -90.0,
        Some("vert" | "eaVert") => 90.0,
        _ => 0.0,
    };
    // `upright`: yazı şekille birlikte dönmez.
    let turn = match body.and_then(|b| b.attr("upright")) {
        Some("1" | "true") if (f.turn.rem_euclid(180.0) - 90.0).abs() < 45.0 => turn - f.turn,
        _ => turn,
    };
    Some(if turn.rem_euclid(360.0) == 0.0 {
        format!(
            "#place(top + left, dx: {}, dy: {}, box(width: {}, height: {}, align({anchor}, block(width: 100%)[{out}])))",
            pt(l), pt(t), pt(w), pt(h)
        )
    } else {
        format!(
            "#place(top + left, dx: {}, dy: {}, box(width: {}, height: {}, place(center + horizon, rotate({turn}deg, box(width: {}, height: {}, align({anchor}, block(width: 100%)[{out}]))))))",
            pt(l), pt(t), pt(w), pt(h), pt(h), pt(w)
        )
    })
}

/// Yazının satırı, yazı tipinin Windows'taki yüksekliğinde (Arial 1,15 em; Calibri 1,22).
fn lined(t: &Type, kit: Kit, pitch: f64, code: &str) -> String {
    let family = map_font(&t.family, kit.fonts).0;
    let (up, down) = match own_box(&t.family) {
        Some(b) => (b.ascent + b.lead, b.descent),
        None => {
            let m = kit.fonts.line_metrics(&family);
            (m.ascent, m.descent)
        }
    };
    format!(
        "text(top-edge: {:.4}em, bottom-edge: {:.4}em, {code})",
        up * pitch,
        -down * pitch
    )
}

/// `a:rPr`/`a:defRPr` alanlarını üstüne yazar.
pub(crate) fn restyle(t: &mut Type, n: Node, kit: Kit) {
    let on = |k: &str| n.attr(k).map(|v| matches!(v, "1" | "true"));
    if let Some(s) = n.attr("sz").and_then(real) {
        t.size = (s / 100.0).clamp(1.0, 400.0);
    }
    t.bold = on("b").unwrap_or(t.bold);
    t.italic = on("i").unwrap_or(t.italic);
    if let Some(c) = n.kid("solidFill").and_then(|f| color(f, kit.palette, None)) {
        t.color = c.0;
    }
    if let Some(f) = n
        .kid("latin")
        .and_then(|l| l.attr("typeface"))
        .filter(|f| !f.starts_with('+'))
    {
        t.family = f.to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typeset::Fonts;
    use crate::xlsx::styles::Palette;
    use crate::Locale;

    /// Satırlar yazı tipinin kendi yüksekliğindedir (gerçek Excel PDF'inde Arial 10 metin kutusu:
    /// 11,51 punto) ve kutunun yazısı sütunlara bölünebilir.
    #[test]
    fn shape_text_has_the_fonts_own_lines_and_columns() {
        let body = |props: &str, pitch: &str| {
            let xml = format!(
                r#"<txBody><bodyPr {props}/><p><pPr>{pitch}</pPr><r><rPr sz="1000"><latin typeface="Arial"/></rPr><t>a</t></r></p><p/></txBody>"#
            );
            let kit = Kit {
                palette: &Palette::default(),
                fonts: crate::xlsx::kit::fonts(),
                locale: Locale::En,
                cells: None,
            };
            let base = Type {
                size: 11.0,
                bold: false,
                italic: false,
                color: "000000".into(),
                family: "Calibri".into(),
            };
            let frame = Frame {
                w: 200.0,
                h: 100.0,
                ..Default::default()
            };
            let code = text_body(parse(&xml).unwrap().root_element(), frame, &base, kit).unwrap();
            let images = crate::typeset::Images::new();
            assert!(crate::typeset::works(code.clone(), kit.fonts, &images));
            code
        };
        let one = body("", "");
        assert!(
            one.contains("top-edge: 0.9380em, bottom-edge: -0.2119em"),
            "{one}"
        );
        assert!(
            one.contains("top-edge: 0.9521em, bottom-edge: -0.2686em"),
            "{one}"
        );
        assert!(!one.contains("columns("));
        let half = body("", r#"<lnSpc><spcPct val="50000"/></lnSpc>"#);
        assert!(half.contains("top-edge: 0.4690em"), "{half}");
        let two = body(r#"numCol="2" spcCol="127000""#, "");
        assert!(two.contains("columns(2, gutter: 10.000pt)"), "{two}");
    }

    #[test]
    fn a_flipped_group_mirrors_what_is_inside() {
        let doc =
            parse(r#"<x><chOff x="0" y="0"/><chExt cx="1270000" cy="1270000"/></x>"#).unwrap();
        let map = group_map(
            Some(doc.root_element()),
            Frame {
                x: 10.0,
                y: 20.0,
                w: 200.0,
                h: 100.0,
                flip: (true, false),
                ..Default::default()
            },
        );
        let f = map(Frame {
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 10.0,
            turn: 30.0,
            flip: (false, false),
        });
        assert_eq!((f.x, f.y, f.w, f.h), (170.0, 20.0, 40.0, 10.0));
        assert_eq!((f.turn, f.flip), (-30.0, (true, false)));
    }

    #[test]
    fn style_numbers_point_into_the_theme() {
        let theme = r#"<a:theme xmlns:a="a"><a:fmtScheme><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"><a:lumMod val="50000"/></a:schemeClr></a:solidFill></a:fillStyleLst>
            <a:lnStyleLst><a:ln w="38100"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst></a:fmtScheme></a:theme>"#;
        let palette = Palette::with_theme(Some(theme)).unwrap();
        let fonts = Fonts::from_data([]);
        let kit = Kit {
            palette: &palette,
            fonts: &fonts,
            locale: Locale::En,
            cells: None,
        };
        let sp = parse(
            r#"<sp><spPr><ln><tailEnd type="oval"/></ln></spPr><style><lnRef idx="1"><srgbClr val="FF0000"/></lnRef>
            <fillRef idx="1"><srgbClr val="808080"/></fillRef><fontRef idx="minor"><srgbClr val="00FF00"/></fontRef></style></sp>"#,
        )
        .unwrap();
        let l = look(sp.root_element(), kit);
        assert_eq!(l.fill, Fill::Paint("rgb(\"#404040\")".into()));
        let line = l.line.unwrap();
        assert_eq!((line.width, line.paint.as_str()), (3.0, "rgb(\"#FF0000\")"));
        assert!(line.ends[0].is_none() && line.ends[1].is_some());
        assert_eq!(l.text.unwrap().0, "00FF00");
    }

    /// Slayttaki yer tutucunun biçemi, ana slaydın "çizgisiz, dolgusuz" demesinden üstündür.
    #[test]
    fn a_style_wins_over_the_layers_below() {
        let palette = Palette::default();
        let fonts = Fonts::from_data([]);
        let kit = Kit {
            palette: &palette,
            fonts: &fonts,
            locale: Locale::En,
            cells: None,
        };
        let own = |idx: u32| {
            format!(
                r#"<sp><spPr/><style><lnRef idx="{idx}"><srgbClr val="FF0000"/></lnRef><fillRef idx="{idx}"><srgbClr val="808080"/></fillRef></style></sp>"#
            )
        };
        let master = parse("<sp><spPr><noFill/><ln><noFill/></ln></spPr></sp>").unwrap();
        for (idx, fill, line) in [
            (2, Fill::Paint("rgb(\"#808080\")".into()), true),
            (0, Fill::None, false),
        ] {
            let text = own(idx);
            let sp = parse(&text).unwrap();
            let l = look_over(sp.root_element(), &[master.root_element()], kit);
            assert_eq!((l.fill, l.line.is_some()), (fill, line));
        }
    }
}
