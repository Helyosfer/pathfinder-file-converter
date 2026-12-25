//! Renkler, dolgular ve çizgiler.

use std::fmt::Write;

use roxmltree::Node;

use super::percent;
use crate::typeset::pt;
use crate::xlsx::styles::Palette;
use crate::xml::{kids_of, real, NodeExt};

/// `RRGGBB` ve örtücülük (0–1).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rgba(pub String, pub f64);

impl Rgba {
    pub fn code(&self) -> String {
        let base = crate::typeset::rgb(&self.0).unwrap_or("black".into());
        if self.1 >= 0.999 {
            base
        } else {
            format!(
                "{base}.transparentize({:.1}%)",
                (1.0 - self.1.clamp(0.0, 1.0)) * 100.0
            )
        }
    }
}

fn scheme(name: &str, p: &Palette, holder: Option<&Rgba>) -> Option<Rgba> {
    let i = match name {
        "lt1" => 0,
        "dk1" => 1,
        "lt2" => 2,
        "dk2" => 3,
        "phClr" => return holder.cloned(),
        // Sunumda zemin ve yazı adları temanın hangi rengine gideceğini ayrı bir tabloda söyler.
        _ => p.map[slot(name)?],
    };
    Some(Rgba(p.theme.get(i)?.clone(), 1.0))
}

/// Renk adının temadaki sırası.
pub(crate) fn slot(name: &str) -> Option<usize> {
    [
        ["bg1", "lt1"],
        ["tx1", "dk1"],
        ["bg2", "lt2"],
        ["tx2", "dk2"],
        ["accent1", ""],
        ["accent2", ""],
        ["accent3", ""],
        ["accent4", ""],
        ["accent5", ""],
        ["accent6", ""],
        ["hlink", ""],
        ["folHlink", ""],
    ]
    .iter()
    .position(|n| !name.is_empty() && n.contains(&name))
}

pub(super) fn to_hsl(c: [f64; 3]) -> [f64; 3] {
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let (l, d) = ((max + min) / 2.0, max - min);
    if d <= 0.0 {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-9);
    let h = if max == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [h, s.min(1.0), l]
}

pub(super) fn from_hsl([h, s, l]: [f64; 3]) -> [f64; 3] {
    let q = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = q * (1.0 - (h.rem_euclid(6.0) % 2.0 - 1.0).abs());
    let m = l - q / 2.0;
    let c = match h.rem_euclid(6.0) as u32 {
        0 => [q, x, 0.0],
        1 => [x, q, 0.0],
        2 => [0.0, q, x],
        3 => [0.0, x, q],
        4 => [x, 0.0, q],
        _ => [q, 0.0, x],
    };
    c.map(|v| (v + m).clamp(0.0, 1.0))
}

pub(super) fn linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
pub(super) fn gamma(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// `n`in çocuklarındaki ilk renk (`srgbClr`, `schemeClr`…), değiştiricileriyle.
pub(crate) fn color(n: Node, p: &Palette, holder: Option<&Rgba>) -> Option<Rgba> {
    n.children()
        .filter(Node::is_element)
        .find_map(|c| one(c, p, holder))
}

/// Renk öğesinin kendisi (`duotone`un çocukları gibi).
pub(crate) fn single(c: Node, p: &Palette, holder: Option<&Rgba>) -> Option<Rgba> {
    one(c, p, holder)
}

fn one(c: Node, p: &Palette, holder: Option<&Rgba>) -> Option<Rgba> {
    let base = match c.local() {
        "srgbClr" => Rgba(c.attr("val").filter(|v| v.len() == 6)?.to_owned(), 1.0),
        "sysClr" => Rgba(
            c.attr("lastClr")
                .filter(|v| v.len() == 6)
                .unwrap_or(match c.attr("val") {
                    Some("window" | "highlightText" | "captionText") => "FFFFFF",
                    Some("btnFace" | "3dLight" | "menu" | "menuBar") => "F0F0F0",
                    Some("btnShadow" | "3dDkShadow") => "A0A0A0",
                    Some("grayText") => "6D6D6D",
                    Some("highlight" | "menuHighlight" | "hotLight") => "0078D7",
                    Some("infoBk") => "FFFFE1",
                    _ => "000000",
                })
                .to_owned(),
            1.0,
        ),
        "schemeClr" => scheme(c.attr("val")?, p, holder)?,
        "prstClr" => Rgba(preset(c.attr("val")?), 1.0),
        "scrgbClr" => {
            let v = |k: &str| gamma(c.attr(k).and_then(percent).unwrap_or(0.0).clamp(0.0, 1.0));
            Rgba(hex([v("r"), v("g"), v("b")]), 1.0)
        }
        "hslClr" => {
            let v = |k: &str| c.attr(k).and_then(percent).unwrap_or(0.0);
            Rgba(
                hex(from_hsl([
                    c.attr("hue").and_then(real).unwrap_or(0.0) / 60_000.0 / 60.0,
                    v("sat").clamp(0.0, 1.0),
                    v("lum").clamp(0.0, 1.0),
                ])),
                1.0,
            )
        }
        _ => return None,
    };
    let bits = u32::from_str_radix(&base.0, 16).ok()?;
    let mut rgb = [16, 8, 0].map(|s| f64::from((bits >> s) & 0xFF) / 255.0);
    let mut alpha = base.1;
    for m in c.children().filter(Node::is_element) {
        let v = m
            .attr("val")
            .and_then(percent)
            .unwrap_or(1.0)
            .clamp(-300.0, 300.0);
        let hsl = |rgb: [f64; 3], f: &dyn Fn(&mut [f64; 3])| {
            let mut h = to_hsl(rgb);
            f(&mut h);
            from_hsl([h[0], h[1].clamp(0.0, 1.0), h[2].clamp(0.0, 1.0)])
        };
        match m.local() {
            "lumMod" => rgb = hsl(rgb, &|h| h[2] *= v),
            "lumOff" => rgb = hsl(rgb, &|h| h[2] += v),
            "lum" => rgb = hsl(rgb, &|h| h[2] = v),
            "satMod" => rgb = hsl(rgb, &|h| h[1] *= v),
            "satOff" => rgb = hsl(rgb, &|h| h[1] += v),
            "sat" => rgb = hsl(rgb, &|h| h[1] = v),
            "hueMod" => rgb = hsl(rgb, &|h| h[0] *= v),
            // Açı 1/60000 derecedir; `v` yüzdeye göre bölünmüştür.
            "hueOff" => rgb = hsl(rgb, &|h| h[0] += v / 36.0),
            "hue" => rgb = hsl(rgb, &|h| h[0] = v / 36.0),
            "comp" => rgb = hsl(rgb, &|h| h[0] += 3.0),
            "shade" => rgb = rgb.map(|c| gamma((linear(c) * v).clamp(0.0, 1.0))),
            "tint" => rgb = rgb.map(|c| gamma((1.0 - (1.0 - linear(c)) * v).clamp(0.0, 1.0))),
            "alpha" => alpha = v.clamp(0.0, 1.0),
            "alphaMod" => alpha = (alpha * v).clamp(0.0, 1.0),
            "alphaOff" => alpha = (alpha + v).clamp(0.0, 1.0),
            "gamma" => rgb = rgb.map(gamma),
            "invGamma" => rgb = rgb.map(linear),
            k if k.starts_with("red") => rgb[0] = channel(rgb[0], &k[3..], v),
            k if k.starts_with("green") => rgb[1] = channel(rgb[1], &k[5..], v),
            k if k.starts_with("blue") => rgb[2] = channel(rgb[2], &k[4..], v),
            "inv" => rgb = rgb.map(|c| 1.0 - c),
            "gray" => rgb = [0.3 * rgb[0] + 0.59 * rgb[1] + 0.11 * rgb[2]; 3],
            _ => {}
        }
    }
    Some(Rgba(hex(rgb), alpha))
}

pub(super) fn hex(c: [f64; 3]) -> String {
    let b = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("{:02X}{:02X}{:02X}", b[0], b[1], b[2])
}

/// Tek renk kanalı; değerler doğrusal ışıktadır.
fn channel(c: f64, how: &str, v: f64) -> f64 {
    let l = linear(c);
    gamma(
        match how {
            "Mod" => l * v,
            "Off" => l + v,
            _ => v,
        }
        .clamp(0.0, 1.0),
    )
}

/// Adıyla yazılan renkler (`ST_PresetColorVal`); web renk adlarıyla aynıdır.
const NAMED: &str = "aliceBlue F0F8FF antiqueWhite FAEBD7 aqua 00FFFF aquamarine 7FFFD4 azure F0FFFF beige F5F5DC bisque FFE4C4 black 000000 blanchedAlmond FFEBCD blue 0000FF blueViolet 8A2BE2 brown A52A2A burlyWood DEB887 cadetBlue 5F9EA0 chartreuse 7FFF00 chocolate D2691E coral FF7F50 cornflowerBlue 6495ED cornsilk FFF8DC crimson DC143C cyan 00FFFF darkBlue 00008B darkCyan 008B8B darkGoldenrod B8860B darkGray A9A9A9 darkGreen 006400 darkKhaki BDB76B darkMagenta 8B008B darkOliveGreen 556B2F darkOrange FF8C00 darkOrchid 9932CC darkRed 8B0000 darkSalmon E9967A darkSeaGreen 8FBC8F darkSlateBlue 483D8B darkSlateGray 2F4F4F darkTurquoise 00CED1 darkViolet 9400D3 deepPink FF1493 deepSkyBlue 00BFFF dimGray 696969 dodgerBlue 1E90FF firebrick B22222 floralWhite FFFAF0 forestGreen 228B22 fuchsia FF00FF gainsboro DCDCDC ghostWhite F8F8FF gold FFD700 goldenrod DAA520 gray 808080 green 008000 greenYellow ADFF2F honeydew F0FFF0 hotPink FF69B4 indianRed CD5C5C indigo 4B0082 ivory FFFFF0 khaki F0E68C lavender E6E6FA lavenderBlush FFF0F5 lawnGreen 7CFC00 lemonChiffon FFFACD lightBlue ADD8E6 lightCoral F08080 lightCyan E0FFFF lightGoldenrodYellow FAFAD2 lightGray D3D3D3 lightGreen 90EE90 lightPink FFB6C1 lightSalmon FFA07A lightSeaGreen 20B2AA lightSkyBlue 87CEFA lightSlateGray 778899 lightSteelBlue B0C4DE lightYellow FFFFE0 lime 00FF00 limeGreen 32CD32 linen FAF0E6 magenta FF00FF maroon 800000 mediumAquamarine 66CDAA mediumBlue 0000CD mediumOrchid BA55D3 mediumPurple 9370DB mediumSeaGreen 3CB371 mediumSlateBlue 7B68EE mediumSpringGreen 00FA9A mediumTurquoise 48D1CC mediumVioletRed C71585 midnightBlue 191970 mintCream F5FFFA mistyRose FFE4E1 moccasin FFE4B5 navajoWhite FFDEAD navy 000080 oldLace FDF5E6 olive 808000 oliveDrab 6B8E23 orange FFA500 orangeRed FF4500 orchid DA70D6 paleGoldenrod EEE8AA paleGreen 98FB98 paleTurquoise AFEEEE paleVioletRed DB7093 papayaWhip FFEFD5 peachPuff FFDAB9 peru CD853F pink FFC0CB plum DDA0DD powderBlue B0E0E6 purple 800080 red FF0000 rosyBrown BC8F8F royalBlue 4169E1 saddleBrown 8B4513 salmon FA8072 sandyBrown F4A460 seaGreen 2E8B57 seaShell FFF5EE sienna A0522D silver C0C0C0 skyBlue 87CEEB slateBlue 6A5ACD slateGray 708090 snow FFFAFA springGreen 00FF7F steelBlue 4682B4 tan D2B48C teal 008080 thistle D8BFD8 tomato FF6347 turquoise 40E0D0 violet EE82EE wheat F5DEB3 white FFFFFF whiteSmoke F5F5F5 yellow FFFF00 yellowGreen 9ACD32";

fn preset(name: &str) -> String {
    // `dkBlue`, `ltGrey` gibi kısa yazılışlar da geçerlidir.
    let full = [("dk", "dark"), ("lt", "light"), ("med", "medium")]
        .iter()
        .find_map(|(a, b)| {
            let rest = name.strip_prefix(a)?;
            rest.starts_with(|c: char| c.is_ascii_uppercase())
                .then(|| format!("{b}{rest}"))
        })
        .unwrap_or_else(|| name.to_owned())
        .replace("Grey", "Gray")
        .replace("grey", "gray");
    let mut it = NAMED.split(' ');
    while let (Some(n), Some(hex)) = (it.next(), it.next()) {
        if n == full {
            return hex.to_owned();
        }
    }
    "000000".to_owned()
}

/// Bir dolgunun sonucu: söylenmemiş, boş ya da Typst boyası.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fill {
    Unset,
    None,
    Paint(String),
}

impl Fill {
    pub fn paint(&self) -> Option<&str> {
        match self {
            Fill::Paint(p) => Some(p),
            _ => None,
        }
    }
}

/// `spPr`, `ln` ya da `rPr`nin içindeki dolgu.
pub(crate) fn fill(n: Node, p: &Palette, holder: Option<&Rgba>) -> Fill {
    for c in n.children().filter(Node::is_element) {
        match c.local() {
            "noFill" => return Fill::None,
            "solidFill" => {
                return color(c, p, holder).map_or(Fill::Unset, |c| Fill::Paint(c.code()));
            }
            "gradFill" => return gradient(c, p, holder),
            "pattFill" => return pattern(c, p, holder),
            _ => {}
        }
    }
    Fill::Unset
}

/// İki rengin karışımı; `k` ilkinin payı.
fn mix(a: &Rgba, b: &Rgba, k: f64) -> Rgba {
    let parts = |c: &Rgba| {
        let v = u32::from_str_radix(&c.0, 16).unwrap_or(0);
        [16, 8, 0].map(|s| f64::from((v >> s) & 0xFF) / 255.0)
    };
    let (x, y) = (parts(a), parts(b));
    Rgba(
        hex([0, 1, 2].map(|i| x[i] * k + y[i] * (1.0 - k))),
        a.1 * k + b.1 * (1.0 - k),
    )
}

/// Desen: noktalı olanlar iki rengin ortalamasına indirgenir, çizgili olanlar çizilir.
fn pattern(c: Node, p: &Palette, holder: Option<&Rgba>) -> Fill {
    let get = |k: &str| c.kid(k).and_then(|n| color(n, p, holder));
    let fg = get("fgClr").unwrap_or(Rgba("000000".into(), 1.0));
    let bg = get("bgClr").unwrap_or(Rgba("FFFFFF".into(), 1.0));
    let name = c.attr("prst").unwrap_or("pct50");
    // Çizgi yönleri, aralığı ve kalınlığı; desenler 8 noktalık karelerdir. Köşegenlerin arası aralığın
    // 1/√2'si olduğu için kalınlıkları da o kadar azdır: kaplanan yerin payı asıl desendeki gibidir.
    let (kinds, step, width): (&str, f64, f64) = match name {
        "horz" => ("h", 6.0, 0.75),
        "vert" => ("v", 6.0, 0.75),
        "ltHorz" => ("h", 3.0, 0.75),
        "ltVert" => ("v", 3.0, 0.75),
        "narHorz" => ("h", 1.5, 0.75),
        "narVert" => ("v", 1.5, 0.75),
        "dkHorz" => ("h", 3.0, 1.5),
        "dkVert" => ("v", 3.0, 1.5),
        "smGrid" => ("hv", 3.0, 0.75),
        "lgGrid" | "cross" => ("hv", 6.0, 0.75),
        "upDiag" => ("u", 6.0, 0.53),
        "dnDiag" => ("d", 6.0, 0.53),
        "ltUpDiag" => ("u", 3.0, 0.53),
        "ltDnDiag" => ("d", 3.0, 0.53),
        "dkUpDiag" => ("u", 3.0, 1.06),
        "dkDnDiag" => ("d", 3.0, 1.06),
        "wdUpDiag" => ("u", 6.0, 1.59),
        "wdDnDiag" => ("d", 6.0, 1.59),
        "diagCross" | "openDmnd" => ("ud", 6.0, 0.53),
        _ => {
            let share = match name {
                "pct5" | "dotGrid" => 0.05,
                "pct10" | "dotDmnd" => 0.1,
                "pct20" | "divot" => 0.2,
                "pct25" | "shingle" | "dashHorz" | "dashVert" | "dashUpDiag" | "dashDnDiag" => 0.25,
                "pct30" | "zigZag" | "wave" => 0.3,
                "pct40" | "smConfetti" | "lgConfetti" => 0.4,
                "pct60" | "weave" | "horzBrick" | "diagBrick" | "plaid" => 0.45,
                "pct70" | "trellis" | "sphere" => 0.7,
                "pct75" => 0.75,
                "pct80" => 0.8,
                "pct90" => 0.9,
                _ => 0.5,
            };
            let share = if name == "pct60" { 0.6 } else { share };
            return Fill::Paint(mix(&fg, &bg, share).code());
        }
    };
    // Karo sekiz aralıktır: sayfaya daha seyrek yayılır, küçük karoların ek yeri çoktur.
    const REPEAT: i32 = 8;
    let side = step * f64::from(REPEAT);
    let (s, line) = (pt(side), format!("{} + {}", pt(width), fg.code()));
    let mut body = format!("place(rect(width: {s}, height: {s}, fill: {}))", bg.code());
    let mut stroke = |a: (f64, f64), b: (f64, f64)| {
        let _ = write!(
            body,
            "; place(line(start: ({}, {}), end: ({}, {}), stroke: {line}))",
            pt(a.0),
            pt(a.1),
            pt(b.0),
            pt(b.1)
        );
    };
    for k in kinds.chars() {
        // Köşegen, karonun köşelerinde kesilmesin diye komşu karonunkilerle birlikte çizilir.
        let from = if matches!(k, 'h' | 'v') { 0 } else { -REPEAT };
        for i in from..REPEAT {
            let at = f64::from(i) * step;
            match k {
                'h' => stroke((0.0, at + step / 2.0), (side, at + step / 2.0)),
                'v' => stroke((at + step / 2.0, 0.0), (at + step / 2.0, side)),
                'd' => stroke((at, 0.0), (at + side, side)),
                _ => stroke((at, side), (at + side, 0.0)),
            }
        }
    }
    Fill::Paint(format!(
        "tiling(size: ({s}, {s}), {GROUND}{}*/ {{ {body} }})",
        bg.code()
    ))
}

/// Desenin zemin rengi, boyanın içinde not olarak durur ([`ground`]).
const GROUND: &str = "/*zemin ";

/// Desenli boyanın zemini. Şekil önce onunla boyanır: karoların arasındaki kıl payı aralıktan kâğıt
/// görünmesin.
pub(crate) fn ground(paint: &str) -> Option<&str> {
    Some(paint.split_once(GROUND)?.1.split_once("*/")?.0)
}

fn gradient(g: Node, p: &Palette, holder: Option<&Rgba>) -> Fill {
    let mut stops: Vec<(f64, Rgba)> = kids_of(g.kid("gsLst"), "gs")
        .take(100)
        .filter_map(|s| {
            let at = s
                .attr("pos")
                .and_then(percent)
                .unwrap_or(0.0)
                .clamp(0.0, 1.0)
                * 100.0;
            Some((at, color(s, p, holder)?))
        })
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    match stops.len() {
        0 => return Fill::Unset,
        1 => return Fill::Paint(stops[0].1.code()),
        _ => {}
    }
    if stops.iter().all(|s| s.1 == stops[0].1) {
        return Fill::Paint(stops[0].1.code());
    }
    // Typst ilk durağın 0, sonuncunun 100 olmasını ister.
    if stops[0].0 > 0.0 {
        stops.insert(0, (0.0, stops[0].1.clone()));
    }
    let last = stops[stops.len() - 1].clone();
    if last.0 < 100.0 {
        stops.push((100.0, last.1));
    }
    let list: Vec<String> = stops
        .iter()
        .map(|(at, c)| format!("({}, {at:.2}%)", c.code()))
        .collect();
    let list = list.join(", ");
    Fill::Paint(if let Some(path) = g.kid("path") {
        // İlk renk `fillToRect`in ortasındadır. Son renk dairede en uzak köşeye, dikdörtgende
        // (elips olarak çizilir) kenarlara varır.
        let to = path.kid("fillToRect");
        let side = |k: &str| {
            to.and_then(|t| t.attr(k))
                .and_then(percent)
                .unwrap_or(0.0)
                .clamp(-10.0, 10.0)
        };
        let (cx, cy) = (
            (side("l") + 1.0 - side("r")) / 2.0,
            (side("t") + 1.0 - side("b")) / 2.0,
        );
        let (rx, ry) = (cx.max(1.0 - cx), cy.max(1.0 - cy));
        let radius = if path.attr("path") == Some("circle") {
            rx.hypot(ry)
        } else {
            rx.max(ry)
        };
        format!(
            "gradient.radial({list}, space: rgb, center: ({:.2}%, {:.2}%), radius: {:.2}%)",
            cx * 100.0,
            cy * 100.0,
            radius * 100.0
        )
    } else {
        let a = g
            .kid("lin")
            .and_then(|l| l.attr("ang"))
            .and_then(real)
            .unwrap_or(0.0)
            / 60_000.0;
        format!(
            "gradient.linear({list}, space: rgb, angle: {:.1}deg)",
            a.rem_euclid(360.0)
        )
    })
}

/// Geçişi şekliyle birlikte aynalar ya da `turn` derece döndürür; başka boya aynı kalır.
pub(crate) fn mirror(paint: &str, flip: (bool, bool), turn: f64) -> String {
    let number = |after: &str, end: char| {
        let at = paint.rfind(after)? + after.len();
        let to = at + paint[at..].find(end)?;
        Some((at, to, paint[at..to].parse::<f64>().ok()?))
    };
    if paint.starts_with("gradient.linear") {
        let Some((at, to, mut a)) = number("angle: ", 'd') else {
            return paint.to_owned();
        };
        if flip.0 {
            a = 180.0 - a;
        }
        if flip.1 {
            a = -a;
        }
        let a = (a + turn).rem_euclid(360.0);
        return format!("{}{a:.1}{}", &paint[..at], &paint[to..]);
    }
    if paint.starts_with("gradient.radial") {
        let (Some(x), Some(y)) = (number("center: (", '%'), number("%, ", '%')) else {
            return paint.to_owned();
        };
        let side = |v: f64, on: bool| if on { 100.0 - v } else { v };
        return format!(
            "{}{:.2}{}{:.2}{}",
            &paint[..x.0],
            side(x.2, flip.0),
            &paint[x.1..y.0],
            side(y.2, flip.1),
            &paint[y.1..]
        );
    }
    paint.to_owned()
}

/// Çizginin ucundaki ok.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct End {
    pub kind: Tip,
    /// Çizgi kalınlığının katı olarak en ve boy.
    pub wide: f64,
    pub long: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tip {
    Triangle,
    Stealth,
    Diamond,
    Oval,
    /// Yalnız iki çizgi.
    Open,
}

/// Çizgi: Typst `stroke` değeri, kalınlığı, boyası ve uçları.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stroke {
    pub code: String,
    pub width: f64,
    pub paint: String,
    /// Başındaki ve sonundaki ok.
    pub ends: [Option<End>; 2],
}

pub(crate) fn stroke(width: f64, paint: &str, dash: Option<&str>) -> Stroke {
    let mut code = format!("(thickness: {}, paint: {paint}", pt(width));
    if let Some(d) = dash {
        let _ = write!(code, ", dash: \"{d}\"");
    }
    code.push(')');
    Stroke {
        code,
        width,
        paint: paint.to_owned(),
        ends: [None; 2],
    }
}

/// `a:ln`. `base`: biçemden gelen (kalınlık, boya); `ln` neyi söylemiyorsa oradan alınır.
pub(crate) fn line(ln: Option<Node>, p: &Palette, base: Option<(f64, String)>) -> Option<Stroke> {
    lines(&[ln], p, base, None)
}

/// Üst üste yazılan `a:ln` öğeleri, güçlüden zayıfa: şeklin kendisi, yerini tuttuğu şekil, tema.
pub(crate) fn lines(
    all: &[Option<Node>],
    p: &Palette,
    base: Option<(f64, String)>,
    holder: Option<&Rgba>,
) -> Option<Stroke> {
    let all: Vec<Node> = all.iter().copied().flatten().collect();
    if all.is_empty() && base.is_none() {
        return None;
    }
    let (bw, bp) = base.map_or((0.75, None), |(w, p)| (w, Some(p)));
    let paint = match all
        .iter()
        .map(|l| fill(*l, p, holder))
        .find(|f| *f != Fill::Unset)
    {
        Some(Fill::None) => return None,
        Some(Fill::Paint(p)) => p,
        _ => bp?,
    };
    let first = |k: &str| all.iter().find_map(|l| l.attr(k));
    let w = first("w").and_then(super::emu_number).unwrap_or(bw);
    let w = w.clamp(0.1, 200.0);
    // Sıfır kalınlık "en ince çizgi"dir.
    let shown = w.max(0.25);
    let mut code = format!("(thickness: {}, paint: {paint}", pt(shown));
    let cap = match first("cap") {
        Some("rnd") => Some("round"),
        Some("sq") => Some("square"),
        _ => None,
    };
    if let Some(array) = dashes(&all) {
        // Boşluklar kalınlığın katıdır; yuvarlak ve kare uçlar boşluğun içine taşar.
        let k = shown.max(0.5);
        let grow = if cap.is_some() { k * 0.999 } else { 0.0 };
        let list: Vec<String> = array
            .iter()
            .enumerate()
            .map(|(i, v)| pt((v * k + if i % 2 == 0 { -grow } else { grow }).max(0.01)))
            .collect();
        let _ = write!(code, ", dash: (array: ({},))", list.join(", "));
    }
    if let Some(c) = cap {
        let _ = write!(code, ", cap: \"{c}\"");
    }
    let join = |k: &str| all.iter().any(|l| l.kid(k).is_some());
    if join("round") {
        code.push_str(", join: \"round\"");
    } else if join("bevel") {
        code.push_str(", join: \"bevel\"");
    }
    code.push(')');
    let end = |k: &str| {
        let e = all.iter().find_map(|l| l.kid(k))?;
        let kind = match e.attr("type")? {
            "triangle" => Tip::Triangle,
            "stealth" => Tip::Stealth,
            "diamond" => Tip::Diamond,
            "oval" => Tip::Oval,
            "arrow" => Tip::Open,
            _ => return None,
        };
        let size = |k: &str| match e.attr(k) {
            Some("sm") => 2.0,
            Some("lg") => 5.0,
            _ => 3.0,
        };
        Some(End {
            kind,
            wide: size("w"),
            long: size("len"),
        })
    };
    Some(Stroke {
        code,
        width: shown,
        paint,
        ends: [end("headEnd"), end("tailEnd")],
    })
}

/// Kesik çizginin dolu ve boş parçaları, kalınlığın katı.
fn dashes(all: &[Node]) -> Option<Vec<f64>> {
    let found = all.iter().find_map(|l| {
        l.kid("prstDash")
            .map(|d| (d, true))
            .or_else(|| l.kid("custDash").map(|d| (d, false)))
    })?;
    let (d, named) = found;
    if !named {
        let v: Vec<f64> = d
            .kids("ds")
            .take(16)
            .flat_map(|s| {
                ["d", "sp"].map(|k| {
                    s.attr(k)
                        .and_then(percent)
                        .unwrap_or(1.0)
                        .clamp(0.0, 1000.0)
                })
            })
            .collect();
        return (!v.is_empty()).then_some(v);
    }
    Some(match d.attr("val")? {
        "dot" => vec![1.0, 3.0],
        "sysDot" => vec![1.0, 1.0],
        "dash" => vec![4.0, 3.0],
        "sysDash" => vec![3.0, 1.0],
        "lgDash" => vec![8.0, 3.0],
        "dashDot" => vec![4.0, 3.0, 1.0, 3.0],
        "sysDashDot" => vec![3.0, 1.0, 1.0, 1.0],
        "lgDashDot" => vec![8.0, 3.0, 1.0, 3.0],
        "lgDashDotDot" => vec![8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        "sysDashDotDot" => vec![3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn read(xml: &str) -> Rgba {
        let doc = parse(xml).unwrap();
        color(doc.root_element(), &Palette::default(), None).unwrap()
    }

    #[test]
    fn colours_and_their_modifiers() {
        let c = |inner: &str| read(&format!("<f>{inner}</f>")).0;
        assert_eq!(c(r#"<prstClr val="dkGreen"/>"#), "006400");
        assert_eq!(c(r#"<prstClr val="ltGrey"/>"#), "D3D3D3");
        assert_eq!(
            c(r#"<srgbClr val="FF0000"><hueOff val="7200000"/></srgbClr>"#),
            "00FF00"
        );
        assert_eq!(c(r#"<srgbClr val="FF0000"><comp/></srgbClr>"#), "00FFFF");
        assert_eq!(c(r#"<srgbClr val="FF2000"><inv/></srgbClr>"#), "00DFFF");
        // 0,3 × 200 + 0,59 × 100 + 0,11 × 0 = 119.
        assert_eq!(c(r#"<srgbClr val="C86400"><gray/></srgbClr>"#), "777777");
        assert_eq!(
            c(r#"<srgbClr val="808080"><lumMod val="50%"/></srgbClr>"#),
            "404040"
        );
        let a = read(
            r#"<f><srgbClr val="112233"><alpha val="50000"/><alphaMod val="50000"/></srgbClr></f>"#,
        );
        assert_eq!(a, Rgba("112233".into(), 0.25));
    }

    #[test]
    fn a_gradient_turns_with_its_shape() {
        let doc = |inner: &str| {
            format!(
                r#"<f><gradFill><gsLst><gs pos="0"><srgbClr val="000000"/></gs><gs pos="100000"><srgbClr val="FFFFFF"/></gs></gsLst>{inner}</gradFill></f>"#
            )
        };
        let paint = |inner: &str| {
            let xml = doc(inner);
            let doc = parse(&xml).unwrap();
            fill(doc.root_element(), &Palette::default(), None)
                .paint()
                .unwrap()
                .to_owned()
        };
        let line = paint(r#"<lin ang="1800000"/>"#);
        let angle = |flip, turn| {
            let m = mirror(&line, flip, turn);
            m[m.rfind("angle: ").unwrap() + 7..].to_owned()
        };
        assert_eq!(angle((false, false), 0.0), "30.0deg)");
        assert_eq!(angle((true, false), 0.0), "150.0deg)");
        assert_eq!(angle((false, true), 0.0), "330.0deg)");
        assert_eq!(angle((true, true), 0.0), "210.0deg)");
        assert_eq!(angle((false, false), -90.0), "300.0deg)");
        let round = paint(
            r#"<path path="circle"><fillToRect l="20000" t="90000" r="80000" b="10000"/></path>"#,
        );
        assert!(round.contains("center: (20.00%, 90.00%)"), "{round}");
        let m = mirror(&round, (true, false), 0.0);
        assert!(m.contains("center: (80.00%, 90.00%)"), "{m}");
        assert_eq!(m.len(), round.len());
        assert_eq!(mirror("white", (true, true), 9.0), "white");
    }

    /// Çizgilerin kapladığı yer asıl desendekidir: açık köşegen dörtte bir, koyusu yarı.
    #[test]
    fn stripes_cover_what_the_original_does() {
        let cover = |name: &str| {
            let xml = format!(
                r#"<f><pattFill prst="{name}"><fgClr><srgbClr val="FF0000"/></fgClr><bgClr><srgbClr val="00FF00"/></bgClr></pattFill></f>"#
            );
            let doc = parse(&xml).unwrap();
            let paint = fill(doc.root_element(), &Palette::default(), None);
            let paint = paint.paint().unwrap().to_owned();
            assert_eq!(ground(&paint), Some("rgb(\"#00FF00\")"));
            let number = |after: &str| -> f64 {
                let t = paint.split_once(after).unwrap().1;
                t.split_once("pt").unwrap().0.parse().unwrap()
            };
            let lines = paint.matches("line(start").count() as f64;
            let slanted = name.contains("Diag");
            // Yatay çizginin iki ucu aynı yükseklikte, düşeyin iki ucu aynı uzaklıktadır.
            for l in paint.split("line(start: (").skip(1) {
                let (from, to) = l.split_once("), end: (").unwrap();
                let (from, to) = (from.split(", "), to.split(')').next().unwrap().split(", "));
                let same: Vec<bool> = from.zip(to).map(|(a, b)| a == b).collect();
                assert_eq!(
                    same,
                    [name.ends_with("Vert"), name.ends_with("Horz")],
                    "{name}"
                );
            }
            // Köşegenler iki karoya yayılır, her birinin karodaki boyu ortalama yarım köşegendir.
            let long = if slanted { 2f64.sqrt() / 2.0 } else { 1.0 };
            lines * long * number("stroke: ") / number("size: (")
        };
        for (name, want) in [
            ("ltDnDiag", 0.25),
            ("dkUpDiag", 0.5),
            ("wdDnDiag", 0.375),
            ("upDiag", 0.125),
            ("ltHorz", 0.25),
            ("dkVert", 0.5),
        ] {
            assert!((cover(name) - want).abs() < 0.01, "{name} {}", cover(name));
        }
        assert_eq!(ground("rgb(\"#00FF00\")"), None);
    }

    #[test]
    fn a_colour_map_moves_background_and_text() {
        let mut p = Palette::default();
        p.map.swap(0, 1);
        let doc = parse(r#"<f><schemeClr val="bg1"/></f>"#).unwrap();
        assert_eq!(color(doc.root_element(), &p, None).unwrap().0, "000000");
        // Doğrudan yazılan tema rengi eşlemeden geçmez.
        let doc = parse(r#"<f><schemeClr val="lt1"/></f>"#).unwrap();
        assert_eq!(color(doc.root_element(), &p, None).unwrap().0, "FFFFFF");
    }

    #[test]
    fn lines_take_what_they_lack_from_the_theme() {
        let own = parse(r#"<ln><tailEnd type="triangle" len="lg"/></ln>"#).unwrap();
        let theme = parse(r#"<ln w="25400"><solidFill><schemeClr val="phClr"/></solidFill><prstDash val="dash"/></ln>"#).unwrap();
        let red = Rgba("FF0000".into(), 1.0);
        let l = lines(
            &[Some(own.root_element()), Some(theme.root_element())],
            &Palette::default(),
            None,
            Some(&red),
        )
        .unwrap();
        assert_eq!((l.width, l.paint.as_str()), (2.0, "rgb(\"#FF0000\")"));
        assert!(l.code.contains("array: (8.000pt, 6.000pt,)"), "{}", l.code);
        assert_eq!(
            l.ends[1].map(|e| (e.kind, e.long)),
            Some((Tip::Triangle, 5.0))
        );
        let none = parse("<ln><noFill/></ln>").unwrap();
        assert!(lines(
            &[Some(none.root_element()), Some(theme.root_element())],
            &Palette::default(),
            None,
            None
        )
        .is_none());
    }
}
