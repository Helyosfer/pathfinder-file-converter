//! Belgedeki SVG resimler. Dosyanın yalnız çizime yarayan kısmı yeniden yazılır: betik, dış dosya,
//! süzgeç ve program bilgisi geçmez. Motorun açamayacağı resim baştan elenir; bozuk bir resim bütün
//! belgeyi düşürmesin.

use std::fmt::Write;

use roxmltree::{Document, Node, ParsingOptions};
use typst::foundations::Bytes;
use typst::visualize::SvgImage;

const MAX_SIZE: usize = 8 << 20;
const MAX_NODES: u32 = 200_000;
/// `use` öğeleri iç içe çoğaltılabilir.
const MAX_COPIES: usize = 500;
const MAX_DEPTH: usize = 100;
const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

pub(crate) fn is_svg(b: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&b[..b.len().min(4096)]);
    let start = head.trim_start_matches('\u{feff}').trim_start();
    start.starts_with('<') && (start.starts_with("<svg") || head.contains("<svg"))
}

/// Temizlenmiş resim ve boyu (punto); açılamıyorsa `None`.
pub(crate) fn clean(b: &[u8]) -> Option<(String, (f64, f64))> {
    if b.len() > MAX_SIZE || !is_svg(b) {
        return None;
    }
    let text = std::str::from_utf8(b).ok()?;
    if text.contains("<!ENTITY") {
        return None;
    }
    let opts = ParsingOptions {
        allow_dtd: true,
        nodes_limit: MAX_NODES,
        ..Default::default()
    };
    let doc = Document::parse_with_options(text, opts).ok()?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return None;
    }
    let mut w = Cleaner {
        out: String::with_capacity(text.len()),
        copies: 0,
    };
    w.element(root, 0)?;
    let image = SvgImage::new(Bytes::from_string(w.out.clone())).ok()?;
    let size = (image.width() * 0.75, image.height() * 0.75);
    (size.0 > 0.0 && size.1 > 0.0 && size.0.is_finite() && size.1.is_finite())
        .then_some((w.out, size))
}

struct Cleaner {
    out: String,
    copies: usize,
}

impl Cleaner {
    fn element(&mut self, n: Node, depth: usize) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let tag = n.tag_name();
        if tag.namespace().is_some_and(|s| s != SVG) {
            return Some(());
        }
        let name = match tag.name() {
            "script" | "foreignObject" | "metadata" | "title" | "desc" | "filter" | "handler"
            | "listener" | "set" | "discard" => return Some(()),
            t if t.starts_with("animate") => return Some(()),
            "a" => "g",
            t => t,
        };
        let link = n
            .attribute((XLINK, "href"))
            .or_else(|| n.attribute("href"))
            .map(str::trim);
        let inner = link.is_some_and(|l| l.starts_with('#'));
        if name == "use" {
            self.copies += 1;
            if self.copies > MAX_COPIES {
                return None;
            }
        }
        // Dışarıdaki resmi ya da çizimi gösteren öğe çizilemez.
        if matches!(name, "use" | "image") && !inner && !(name == "image" && link.is_some_and(own))
        {
            return Some(());
        }
        let _ = write!(self.out, "<{name}");
        if depth == 0 {
            let _ = write!(self.out, " xmlns=\"{SVG}\" xmlns:xlink=\"{XLINK}\"");
        }
        for a in n.attributes() {
            let key = match a.namespace() {
                None if a.name() == "href" || a.name().starts_with("on") => continue,
                None if a.name() == "filter" => continue,
                None => a.name().to_owned(),
                Some(XML) => format!("xml:{}", a.name()),
                _ => continue,
            };
            let value = if key == "style" {
                rules(a.value())
            } else {
                a.value().to_owned()
            };
            if !reaches_out(&value) {
                let _ = write!(self.out, " {key}=\"{}\"", escape(&value));
            }
        }
        if let Some(l) = link.filter(|l| inner || name == "image" && own(l)) {
            let _ = write!(self.out, " xlink:href=\"{}\"", escape(l));
        }
        self.out.push('>');
        let written = matches!(name, "text" | "tspan" | "textPath" | "style");
        for c in n.children() {
            if c.is_element() {
                self.element(c, depth + 1)?;
            } else if let Some(t) = c.text().filter(|_| c.is_text() && written) {
                if name == "style" && (reaches_out(t) || t.contains("@import")) {
                    return None;
                }
                self.out.push_str(&escape(t));
            }
        }
        let _ = write!(self.out, "</{name}>");
        Some(())
    }
}

/// Resmin verisi SVG'nin içinde mi?
fn own(link: &str) -> bool {
    ["png", "jpeg", "jpg", "gif", "webp"]
        .iter()
        .any(|k| link.starts_with(&format!("data:image/{k};")))
}

/// `url(…)` dosyanın dışını mı gösteriyor?
fn reaches_out(v: &str) -> bool {
    v.split("url(")
        .skip(1)
        .any(|r| !r.trim_start_matches(['"', '\'', ' ']).starts_with('#'))
}

/// `style` özniteliğinden süzgeçler çıkarılır: süzgeci bulunamayan şekil hiç çizilmez.
fn rules(v: &str) -> String {
    v.split(';')
        .filter(|r| !r.trim_start().starts_with("filter"))
        .collect::<Vec<_>>()
        .join(";")
}

fn escape(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(body: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\"><svg xmlns=\"{SVG}\" xmlns:xlink=\"{XLINK}\" xmlns:i=\"http://inkscape\" width=\"20\" height=\"10\" i:file=\"/home/alice/gizli.svg\">{body}</svg>"
        )
    }

    #[test]
    fn only_the_drawing_is_kept() {
        let (out, size) = clean(
            svg("<metadata>Ayşe</metadata><script>alert(1)</script><rect id=\"r\" width=\"5\" height=\"5\" onclick=\"x()\" style=\"fill:red;filter:url(#f)\"/><use xlink:href=\"#r\" x=\"9\"/><image href=\"http://x/a.png\" width=\"5\" height=\"5\"/><image href=\"komsu.png\" width=\"5\" height=\"5\"/><image xlink:href=\"/etc/passwd\" width=\"5\" height=\"5\"/><image href=\"data:image/png;base64,AAAA\" width=\"5\" height=\"5\"/><path d=\"M0 0h5\" fill=\"url(http://x/y)\"/><text x=\"1\" y=\"5\">a &lt; b</text>")
                .as_bytes(),
        )
        .unwrap();
        assert_eq!(size, (15.0, 7.5));
        // Yanındaki dosyayı gösteren resim dizgiyi durdururdu.
        for gone in [
            "Ayşe", "alice", "alert", "onclick", "http://x", "filter", "komsu", "passwd",
        ] {
            assert!(!out.contains(gone), "{gone}: {out}");
        }
        for kept in [
            "fill:red",
            "xlink:href=\"#r\"",
            "a &lt; b",
            "M0 0h5",
            "base64,AAAA",
        ] {
            assert!(out.contains(kept), "{kept}: {out}");
        }
        // Bir kez daha temizlemek bir şey değiştirmez.
        assert_eq!(clean(out.as_bytes()).unwrap().0, out);
    }

    #[test]
    fn broken_and_hostile_drawings_are_refused() {
        let deep = "<g>".repeat(500) + &"</g>".repeat(500);
        let many = "<use xlink:href=\"#r\"/>".repeat(MAX_COPIES + 1);
        let bomb = format!(
            "<!DOCTYPE svg [<!ENTITY a \"aaaa\">]><svg xmlns=\"{SVG}\" width=\"5\" height=\"5\"><text>&a;</text></svg>"
        );
        for bad in [
            svg(&deep),
            svg(&many),
            bomb,
            svg("").replace("width=\"20\"", "width=\"0\""),
            svg("<g>"),
            svg("<style>@import url(http://x/a.css);</style>"),
            "<html/>".into(),
            "VCLMTF".into(),
            String::new(),
        ] {
            assert!(clean(bad.as_bytes()).is_none(), "{:.200}", bad);
        }
    }

    /// Birbirini çoğaltan parçalar motorun öğe sınırına takılır; bellek ve süre patlamaz.
    #[test]
    fn copies_of_copies_do_not_explode() {
        let mut body = String::from("<g id=\"a0\"><rect width=\"1\" height=\"1\"/></g>");
        for i in 1..12 {
            let _ = write!(body, "<g id=\"a{i}\">");
            for _ in 0..12 {
                let _ = write!(body, "<use xlink:href=\"#a{}\"/>", i - 1);
            }
            body.push_str("</g>");
        }
        clean(svg(&body).as_bytes());
    }
}
