//! Üst ve alt bilgi.

use std::fmt::Write as _;
use std::rc::Rc;

use roxmltree::Node;

use super::look::{Font, Looks};
use super::paint::{box_of, runs, Ink};
use super::read::Pen;
use super::Run;
use crate::odf::style::{Bag, Border, Scope, Script};
use crate::typeset::pt;
use crate::xml::NodeExt;
use crate::{Fonts, Locale};

type Paras = Vec<Vec<Run>>;

/// Boş satırın yüksekliği (Liberation Sans 10).
const BLANK: f64 = 11.2;

/// Sol, orta, sağ.
#[derive(Default)]
struct Regions([Paras; 3]);

/// Sayfa biçeminin üst ya da alt bilgi alanı; boylar punto, hücrelerle birlikte küçülür.
#[derive(Default)]
pub(super) struct Band {
    /// Hücrelerle arasındaki boşluk dahil.
    pub tall: f64,
    gap: f64,
    side: (f64, f64),
    back: Option<String>,
    lines: [Option<Border>; 4],
    /// Olağan, çift numaralı ve ilk sayfa.
    texts: [Option<Regions>; 3],
}

impl Band {
    /// Sayfa biçemi yazılmamış belgeninki: üstte tablonun adı, altta sayfa numarası.
    pub fn usual(top: bool, looks: &Looks, locale: Locale) -> Band {
        let text = match (top, locale) {
            (true, _) => "\u{3}",
            (false, Locale::Tr) => "Sayfa \u{1}",
            (false, Locale::En | Locale::Other(_)) => "Page \u{1}",
        };
        let mut font = (*looks.cell("Default").fonts[0]).clone();
        font.color = None;
        let run = Run {
            text: text.into(),
            font: Rc::new(font),
            link: None,
        };
        Band {
            tall: 21.26,
            gap: 7.09,
            texts: [Some(Regions([vec![], vec![vec![run]], vec![]])), None, None],
            ..Default::default()
        }
    }

    pub fn read<'a>(
        master: Node<'a, 'a>,
        layout: Option<Node<'a, 'a>>,
        top: bool,
        looks: &Looks<'_, 'a>,
        fonts: &Fonts,
    ) -> Band {
        let (name, style) = if top {
            ("header", "header-style")
        } else {
            ("footer", "footer-style")
        };
        let shown = |k: &str| master.kid(k).filter(|n| n.attr("display") != Some("false"));
        // Alanı sayfa düzeni açar, yazısı sayfa biçemindedir; yazısı hiç anılmayan alan boş kalır.
        let main = shown(name);
        let Some(s) = layout.and_then(|l| l.kid(style)).filter(|s| {
            main.is_some()
                || master.kid(name).is_none() && s.kid("header-footer-properties").is_some()
        }) else {
            return Band::default();
        };
        let mut b = Bag::default();
        if let Some(p) = s.kid("header-footer-properties") {
            b.read(p);
        }
        let len = |k: &str| b.len(k).unwrap_or(0.0).clamp(0.0, 3000.0);
        let texts = [
            main.map(|n| regions(n, looks)),
            shown(&format!("{name}-left")).map(|n| regions(n, looks)),
            // Boş da olabilir: ilk sayfada hiçbir şey yazmaz.
            shown(&format!("{name}-first")).map(|n| regions(n, looks)),
        ];
        let mut out = Band {
            tall: 0.0,
            gap: len(if top { "margin-bottom" } else { "margin-top" }),
            side: (len("margin-left"), len("margin-right")),
            back: b.color("background-color"),
            lines: b.borders(),
            texts,
        };
        let text = out
            .texts
            .iter()
            .flatten()
            .flat_map(|r| &r.0)
            .map(|p| height(p, fonts))
            .fold(0.0, f64::max);
        let least = len("min-height").max(len("height"));
        out.tall = least.max(text + out.gap);
        out
    }

    /// `at`: alanın sol üst köşesi; `wide`: genişliği. `fill`: alan işaretinin yerine geçen yazı.
    pub fn draw(
        &self,
        at: (f64, f64),
        wide: f64,
        top: bool,
        which: (bool, bool),
        fill: &dyn Fn(char) -> String,
        fonts: &Fonts,
    ) -> (String, usize) {
        let (first, left) = which;
        let pick = |i: usize, on: bool| self.texts[i].as_ref().filter(|_| on);
        let Some(r) = pick(2, first)
            .or_else(|| pick(1, left))
            .or(self.texts[0].as_ref())
        else {
            return (String::new(), 0);
        };
        let x = at.0 + self.side.0;
        let w = (wide - self.side.0 - self.side.1).max(1.0);
        let h = (self.tall - self.gap).max(0.0);
        let y = if top { at.1 } else { at.1 + self.gap };
        let mut o = box_of([x, y, x + w, y + h], self.back.as_deref(), &self.lines);
        let mut n = 0;
        for (p, a) in r.0.iter().zip(["left", "center", "right"]) {
            if p.is_empty() {
                continue;
            }
            let mut body = String::new();
            for (i, l) in p.iter().enumerate() {
                if i > 0 {
                    body.push_str("#parbreak()");
                }
                let l: Vec<Run> = l
                    .iter()
                    .map(|r| {
                        let mut r = r.clone();
                        if r.text.contains(|c: char| c < '\u{5}') {
                            r.text = r
                                .text
                                .chars()
                                .map(|c| if c < '\u{5}' { fill(c) } else { c.into() })
                                .collect();
                        }
                        r
                    })
                    .collect();
                if l.is_empty() {
                    let _ = write!(body, "#v({})", pt(BLANK));
                }
                body += &runs(&l, fonts, Ink::Points, None);
            }
            // Yazı alanın ortasındadır.
            o += &format!(
                "#many({}, {}, {}, horizon, {a}, false)[{body}]\n",
                pt(x),
                pt(y + h / 2.0),
                pt(w)
            );
            n += 1;
        }
        (o, n)
    }
}

fn height(p: &Paras, fonts: &Fonts) -> f64 {
    p.iter()
        .map(|l| {
            let tall = |f: &Font| super::paint::tall(f, fonts);
            let n = l
                .iter()
                .map(|r| r.text.matches('\n').count())
                .sum::<usize>()
                + 1;
            let h = l.iter().map(|r| tall(&r.font)).fold(0.0, f64::max);
            (if h > 0.0 { h } else { BLANK }) * n as f64
        })
        .sum()
}

fn regions<'a>(n: Node<'a, 'a>, looks: &Looks<'_, 'a>) -> Regions {
    // Hücrelerin varsayılan yazısı burada da geçerlidir; rengi hariç (ölçülmüş).
    let mut base = looks.cell("Default").style.text.clone();
    base.remove("color");
    let font = |_: &str, script: Script, bag: &Bag<'a>| Rc::new(Font::read(looks.st, bag, script));
    let paras = |n: Node<'a, 'a>| -> Paras {
        let mut out: Paras = n
            .kids("p")
            .take(100)
            .filter_map(|p| {
                Pen::new(looks.st, &font, Scope::Master, true)
                    .paragraph(p, &base)
                    .ok()
            })
            .collect();
        if out.iter().all(Vec::is_empty) {
            out.clear();
        }
        out
    };
    let part = |k: &str| n.kid(k).map(paras).unwrap_or_default();
    // Bölgesiz yazı ortadadır.
    Regions([
        part("region-left"),
        if n.kid("region-center").is_some() {
            part("region-center")
        } else {
            paras(n)
        },
        part("region-right"),
    ])
}
