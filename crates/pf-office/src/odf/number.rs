//! Sayı biçemleri (`number:number-style` …) → Excel biçim kodu.

use roxmltree::Node;

use super::style::{Scope, Styles};
use crate::xml::{real, NodeExt};

/// Biçem adından kod; tanınmıyorsa `None`.
pub(crate) fn code(st: &Styles, name: &str, scope: Scope) -> Option<String> {
    let n = find(st, name, scope)?;
    let main = one(n);
    // Koşullu parçalar: `[>=0]…;…`. Excel'de koşullular önce yazılır.
    let mut parts = vec![];
    for m in n.kids("map").take(2) {
        let cond = m
            .attr("condition")
            .and_then(|c| c.trim().strip_prefix("value()"))
            .map(|c| c.replace(' ', "").replace("!=", "<>"));
        let (Some(c), Some(t)) = (
            cond,
            m.attr("apply-style-name").and_then(|n| find(st, n, scope)),
        ) else {
            continue;
        };
        parts.push(format!("[{c}]{}", one(t)));
    }
    parts.push(main);
    // İki parçalı alışılmış biçim: `artı;eksi`.
    if let [a, b] = parts.as_slice() {
        if let Some(a) = a.strip_prefix("[>=0]") {
            return Some(format!("{a};{b}"));
        }
    }
    Some(parts.join(";"))
}

fn find<'a>(st: &Styles<'a>, name: &str, scope: Scope) -> Option<Node<'a, 'a>> {
    [
        "number-style",
        "currency-style",
        "percentage-style",
        "date-style",
        "time-style",
        "boolean-style",
        "text-style",
    ]
    .iter()
    .find_map(|f| st.node(f, name, scope))
}

/// `number:number` öğesi hiçbir şey istemiyor: sayı olduğu gibi yazılır.
pub(crate) fn general(n: Node) -> bool {
    let min = n.attr("min-integer-digits").and_then(real);
    n.local() == "number"
        && n.attr("decimal-places").is_none()
        && min.unwrap_or(0.0) <= 1.0
        && n.attr("grouping").is_none()
}

fn literal(t: &str, out: &mut String) {
    if t.is_empty() {
        return;
    }
    if t.chars()
        .all(|c| matches!(c, ' ' | '-' | '/' | ':' | '(' | ')'))
    {
        out.push_str(t);
        return;
    }
    out.push('"');
    out.extend(t.chars().filter(|c| *c != '"'));
    out.push('"');
}

fn one(n: Node) -> String {
    let mut o = String::new();
    if let Some(c) = n.kid("text-properties").and_then(|t| t.attr("color")) {
        o += match c.to_lowercase().as_str() {
            "#ff0000" => "[Red]",
            "#0000ff" => "[Blue]",
            "#00ff00" => "[Green]",
            "#000000" => "",
            "#ffffff" => "[White]",
            "#ffff00" => "[Yellow]",
            "#00ffff" => "[Cyan]",
            "#ff00ff" => "[Magenta]",
            _ => "",
        };
    }
    let long = |k: Node| k.attr("style") == Some("long");
    let elapsed = n.attr("truncate-on-overflow") == Some("false");
    let mut first_time = true;
    for k in n.children().filter(Node::is_element) {
        let count = |a: &str| {
            k.attr(a)
                .and_then(real)
                .map(|v| v.clamp(0.0, 30.0) as usize)
        };
        match k.local() {
            "number" => {
                let min = count("min-integer-digits").unwrap_or(0);
                let dec = count("decimal-places").unwrap_or(0);
                let must = count("min-decimal-places")
                    .or_else(|| (k.attr("decimal-replacement") == Some("")).then_some(0))
                    .unwrap_or(dec)
                    .min(dec);
                if general(k) {
                    o += "General";
                    continue;
                }
                if k.attr("grouping") == Some("true") {
                    let z = "0".repeat(min.min(4));
                    let pad = "#".repeat(4usize.saturating_sub(min));
                    let all: Vec<char> = format!("{pad}{z}").chars().collect();
                    o.push(all[0]);
                    o.push(',');
                    o.extend(&all[1..]);
                } else if min == 0 {
                    o.push('#');
                } else {
                    o += &"0".repeat(min);
                }
                if dec > 0 {
                    o.push('.');
                    o += &"0".repeat(must);
                    o += &"#".repeat(dec - must);
                }
                // Binlere bölünmüş gösterim.
                let k = k.attr("display-factor").and_then(real).unwrap_or(1.0);
                if k >= 1000.0 {
                    o += &",".repeat(((k.log10() / 3.0).round() as usize).min(5));
                }
            }
            "scientific-number" => {
                o += &"0".repeat(count("min-integer-digits").unwrap_or(1).max(1));
                let dec = count("decimal-places").unwrap_or(2);
                if dec > 0 {
                    o.push('.');
                    o += &"0".repeat(dec);
                }
                o += "E+";
                o += &"0".repeat(count("min-exponent-digits").unwrap_or(2).max(1));
            }
            "fraction" => {
                if k.attr("min-integer-digits").is_some() {
                    o += "# ";
                }
                let num = count("min-numerator-digits").unwrap_or(1).max(1);
                o += &"?".repeat(num);
                o.push('/');
                match k.attr("denominator-value").and_then(real) {
                    Some(d) if d > 0.0 => o += &format!("{d:.0}"),
                    _ => o += &"?".repeat(count("min-denominator-digits").unwrap_or(1).max(1)),
                }
            }
            "text" => literal(k.text().unwrap_or(""), &mut o),
            "fill-character" => {}
            "currency-symbol" => literal(k.text().unwrap_or(""), &mut o),
            "text-content" => o.push('@'),
            "boolean" => o += "General",
            "day" => o += if long(k) { "dd" } else { "d" },
            "day-of-week" => o += if long(k) { "dddd" } else { "ddd" },
            "month" => {
                o += match (k.attr("textual") == Some("true"), long(k)) {
                    (true, true) => "mmmm",
                    (true, false) => "mmm",
                    (_, true) => "mm",
                    _ => "m",
                }
            }
            "year" => o += if long(k) { "yyyy" } else { "yy" },
            "era" => {}
            "hours" | "minutes" | "seconds" => {
                let c = &k.local()[..1];
                let mut t = c.repeat(if long(k) { 2 } else { 1 });
                if elapsed && first_time {
                    t = format!("[{t}]");
                }
                first_time = false;
                o += &t;
                if let Some(d) = count("decimal-places").filter(|d| *d > 0) {
                    o.push('.');
                    o += &"0".repeat(d.min(3));
                }
            }
            "am-pm" => o += "AM/PM",
            _ => {}
        }
    }
    // Yüzde işareti metin olarak yazılır; Excel'de biçimin kendisidir.
    if n.local() == "percentage-style" {
        o = o.replace("\"%\"", "%").replace("\" %\"", " %");
        if !o.contains('%') {
            o.push('%');
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn number_styles_become_format_codes() {
        let doc = parse(
            r##"<d><automatic-styles>
            <number-style name="N1"><number decimal-places="2" min-integer-digits="1" grouping="true"/></number-style>
            <percentage-style name="N2"><number decimal-places="1" min-integer-digits="1"/><text>%</text></percentage-style>
            <date-style name="N3"><day style="long"/><text>.</text><month style="long"/><text>.</text><year style="long"/></date-style>
            <time-style name="N4" truncate-on-overflow="false"><hours/><text>:</text><minutes style="long"/></time-style>
            <currency-style name="N5P0"><number decimal-places="2" min-integer-digits="1"/><text> </text><currency-symbol>€</currency-symbol></currency-style>
            <currency-style name="N5"><text-properties color="#ff0000"/><text>-</text><number decimal-places="2" min-integer-digits="1"/><text> </text><currency-symbol>€</currency-symbol><map condition="value()&gt;=0" apply-style-name="N5P0"/></currency-style>
            <number-style name="N6"><number min-integer-digits="1"/></number-style>
            <number-style name="N7"><scientific-number decimal-places="3" min-integer-digits="1" min-exponent-digits="2"/></number-style>
            </automatic-styles></d>"##,
        )
        .unwrap();
        let st = Styles::load(doc.root_element(), None);
        let c = |n: &str| code(&st, n, Scope::Body);
        assert_eq!(c("N1").as_deref(), Some("#,##0.00"));
        assert_eq!(c("N2").as_deref(), Some("0.0%"));
        assert_eq!(c("N3").as_deref(), Some("dd\".\"mm\".\"yyyy"));
        assert_eq!(c("N4").as_deref(), Some("[h]:mm"));
        assert_eq!(c("N5").as_deref(), Some("0.00 \"€\";[Red]-0.00 \"€\""));
        assert_eq!(c("N6").as_deref(), Some("General"));
        assert_eq!(c("N7").as_deref(), Some("0.000E+00"));
        assert_eq!(c("yok"), None);
    }
}
