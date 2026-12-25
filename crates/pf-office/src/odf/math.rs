//! MathML → Word denklemi (OMML).

use std::fmt::Write as _;

use roxmltree::Node;

use super::{esc, MAX_DEPTH};
use crate::xml::NodeExt;

pub(crate) fn convert(math: Node) -> String {
    let mut out = String::new();
    row(math, &mut out, 0);
    out
}

fn kids<'a, 'i>(n: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    n.children().filter(Node::is_element).collect()
}

fn row(n: Node, out: &mut String, depth: usize) {
    let list = kids(n);
    let mut i = 0;
    while i < list.len() {
        // Toplam ve integral, ardından gelen terimi içine alır.
        if let Some((sign, low, high)) = nary(list[i]) {
            let _ = write!(
                out,
                "<m:nary><m:naryPr><m:chr m:val=\"{}\"/></m:naryPr>",
                esc(&sign)
            );
            for (tag, x) in [("sub", low), ("sup", high)] {
                let _ = write!(out, "<m:{tag}>");
                if let Some(x) = x {
                    one(x, out, depth + 1);
                }
                let _ = write!(out, "</m:{tag}>");
            }
            out.push_str("<m:e>");
            if let Some(x) = list.get(i + 1) {
                one(*x, out, depth + 1);
                i += 1;
            }
            out.push_str("</m:e></m:nary>");
        } else {
            one(list[i], out, depth);
        }
        i += 1;
    }
}

type Nary<'a, 'i> = (String, Option<Node<'a, 'i>>, Option<Node<'a, 'i>>);

fn nary<'a, 'i>(n: Node<'a, 'i>) -> Option<Nary<'a, 'i>> {
    let k = kids(n);
    let sign = k.first().filter(|s| s.local() == "mo")?.text()?.trim();
    if !sign.chars().all(|c| "∑∏∐∫∬∭∮⋃⋂⨁⨂".contains(c)) || sign.is_empty() {
        return None;
    }
    let (low, high) = match n.local() {
        "munderover" | "msubsup" => (k.get(1), k.get(2)),
        "munder" | "msub" => (k.get(1), None),
        "mover" | "msup" => (None, k.get(1)),
        _ => return None,
    };
    Some((sign.to_owned(), low.copied(), high.copied()))
}

fn text(t: &str, plain: bool, out: &mut String) {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        return;
    }
    let pr = if plain {
        "<m:rPr><m:sty m:val=\"p\"/></m:rPr>"
    } else {
        ""
    };
    let _ = write!(
        out,
        "<m:r>{pr}<m:t xml:space=\"preserve\">{}</m:t></m:r>",
        esc(&t)
    );
}

fn one(n: Node, out: &mut String, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    let k = kids(n);
    let d = depth + 1;
    let part = |out: &mut String, tag: &str, i: usize| {
        let _ = write!(out, "<m:{tag}>");
        if let Some(x) = k.get(i) {
            one(*x, out, d);
        }
        let _ = write!(out, "</m:{tag}>");
    };
    match n.local() {
        "mi" => {
            // Tek harfli ad eğik, çok harfli (sin, log) düz yazılır.
            let t = n.text().unwrap_or("");
            let plain = n.attr("mathvariant") == Some("normal") || t.trim().chars().count() > 1;
            text(t, plain, out);
        }
        "mn" | "mo" | "mtext" | "ms" => text(n.text().unwrap_or(""), true, out),
        "mspace" => text("\u{a0}", true, out),
        "msup" => {
            out.push_str("<m:sSup>");
            part(out, "e", 0);
            part(out, "sup", 1);
            out.push_str("</m:sSup>");
        }
        "msub" => {
            out.push_str("<m:sSub>");
            part(out, "e", 0);
            part(out, "sub", 1);
            out.push_str("</m:sSub>");
        }
        "msubsup" => {
            out.push_str("<m:sSubSup>");
            part(out, "e", 0);
            part(out, "sub", 1);
            part(out, "sup", 2);
            out.push_str("</m:sSubSup>");
        }
        "mfrac" => {
            out.push_str("<m:f>");
            part(out, "num", 0);
            part(out, "den", 1);
            out.push_str("</m:f>");
        }
        "msqrt" => {
            out.push_str("<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>");
            row(n, out, d);
            out.push_str("</m:e></m:rad>");
        }
        "mroot" => {
            out.push_str("<m:rad>");
            part(out, "deg", 1);
            part(out, "e", 0);
            out.push_str("</m:rad>");
        }
        "munder" => {
            out.push_str("<m:limLow>");
            part(out, "e", 0);
            part(out, "lim", 1);
            out.push_str("</m:limLow>");
        }
        "mover" => {
            let mark = k.get(1).and_then(|m| m.text()).map(str::trim);
            if let Some(m) = mark.filter(|m| m.chars().count() == 1 && k[1].local() == "mo") {
                let _ = write!(
                    out,
                    "<m:acc><m:accPr><m:chr m:val=\"{}\"/></m:accPr>",
                    esc(m)
                );
                part(out, "e", 0);
                out.push_str("</m:acc>");
            } else {
                out.push_str("<m:limUpp>");
                part(out, "e", 0);
                part(out, "lim", 1);
                out.push_str("</m:limUpp>");
            }
        }
        "munderover" => {
            out.push_str("<m:limUpp><m:e><m:limLow>");
            part(out, "e", 0);
            part(out, "lim", 1);
            out.push_str("</m:limLow></m:e>");
            part(out, "lim", 2);
            out.push_str("</m:limUpp>");
        }
        "mtable" => {
            out.push_str("<m:m>");
            for r in n.kids("mtr") {
                out.push_str("<m:mr>");
                for c in r.kids("mtd") {
                    out.push_str("<m:e>");
                    row(c, out, d);
                    out.push_str("</m:e>");
                }
                out.push_str("</m:mr>");
            }
            out.push_str("</m:m>");
        }
        "mfenced" => {
            text(n.attr("open").unwrap_or("("), true, out);
            row(n, out, d);
            text(n.attr("close").unwrap_or(")"), true, out);
        }
        // Yalnız gösterim: anlam açıklamaları (StarMath kaynağı) yazılmaz.
        "semantics" => {
            if let Some(x) = k.first() {
                one(*x, out, d);
            }
        }
        "annotation" | "annotation-xml" | "mphantom" | "maligngroup" | "malignmark" => {}
        _ => row(n, out, d),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn plain(x: &str) -> String {
        let doc = format!("<m:oMath xmlns:m=\"m\">{x}</m:oMath>");
        let d = parse(&doc).unwrap();
        d.descendants()
            .filter_map(|n| n.text())
            .filter(|t| !t.is_empty())
            .fold(String::new(), |a, t| if a.ends_with(t) { a } else { a + t })
    }

    #[test]
    fn formulas_keep_their_structure() {
        let d = parse(
            "<math><semantics><mrow><mi>x</mi><mo>=</mo><mfrac><msqrt><mn>2</mn></msqrt><msup><mi>y</mi><mn>3</mn></msup></mfrac>
             <munderover><mo>∑</mo><mi>i</mi><mi>n</mi></munderover><mi>k</mi></mrow><annotation>x = {sqrt 2} over y^3</annotation></semantics></math>",
        )
        .unwrap();
        let x = convert(d.root_element());
        assert!(x.contains("<m:f><m:num><m:rad>"), "{x}");
        assert!(x.contains("<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub><m:r><m:t xml:space=\"preserve\">i"));
        assert_eq!(plain(&x), "x=2y3ink");
        let deep = format!(
            "<math>{}<mi>x</mi>{}</math>",
            "<mrow>".repeat(500),
            "</mrow>".repeat(500)
        );
        convert(parse(&deep).unwrap().root_element());
    }
}
