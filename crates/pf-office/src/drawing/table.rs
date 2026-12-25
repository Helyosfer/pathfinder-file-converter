//! DrawingML tabloları (`a:tbl`) ve tablo stilleri. PowerPoint yalnız kullandığı hazır stilleri
//! dosyaya yazar, başka programlar hiç yazmaz; hazır olanlar burada kısa biçimde durur.

use std::fmt::Write;

use roxmltree::Node;

use super::color::{color, fill, lines, Fill, Stroke};
use super::paint::Painter;
use super::shape::{turned, Frame};
use super::text::{margin, Run, SET};
use crate::typeset::pt;
use crate::warning::Warning;
use crate::xml::{kids_of, parse, NodeExt};

const MAX_COLUMNS: usize = 256;
const MAX_ROWS: usize = 2_000;

const GRID: &str = "5940675A-B579-460E-94D1-54222C63F5DA";

/// Hazır stillerin numaraları: aile, sonra vurgu rengi 0 (siyah)–6.
const KNOWN: &str = "\
N 2D5ABB26-0587-4C30-8999-92F81FD0307C
G 5940675A-B579-460E-94D1-54222C63F5DA
T1 - 3C2FFA5D-87B4-456A-9821-1D502468CF0F 284E427A-3D55-4303-BF80-6455036E1DE7 69C7853C-536D-4A76-A0AE-DD22124D55A5 775DCB02-9BB8-47FD-8907-85C794F793BA 35758FB7-9AC5-4552-8A53-C91805E547FA 08FB837D-C827-4EFA-A057-4D05807E0F7C
T2 - D113A9D2-9D6B-4929-AA2D-F23B5EE8CBE7 18603FDC-E32A-4AB5-989C-0864C3EAD2B8 306799F8-075E-4A3A-A7F6-7FBC6576F1A4 E269D01E-BC32-4049-B463-5C60D7B0CCD2 327F97BB-C833-4FB7-BDE5-3F7075034690 638B1855-1B75-4FBE-930C-398BA8C253C6
L1 9D7B26C5-4107-4FEC-AEDC-1716B250A1EF 3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5 0E3FDE45-AF77-4B5C-9715-49D594BDF05E C083E6E3-FA7D-4D7B-A595-EF9225AFEA82 D27102A9-8310-4765-A935-A1911B00CA55 5FD0F851-EC5A-4D38-B0AD-8093EC10F338 68D230F3-CF80-4859-8CE7-A43EE81993B5
L2 7E9639D4-E3E2-4D34-9284-5A2195B3D0D7 69012ECD-51FC-41F1-AA8D-1B2483CD663E 72833802-FEF1-4C79-8D5D-14CF1EAF98D9 F2DE63D5-997A-4646-A377-4702673A728D 17292A2E-F333-43FB-9621-5CBBE7FDCDCB 5A111915-BE36-4E01-A7E5-04B1672EAD32 912C8C85-51F0-491E-9774-3900AFEF0FD7
L3 616DA210-FB5B-4158-B5E0-FEB733F419BA BC89EF96-8CEA-46FF-86C4-4CE0E7609802 5DA37D80-6434-44D0-A028-1B22A696006F 8799B23B-EC83-4686-B30A-512413B5E67A ED083AE6-46FA-4A59-8FB0-9F97EB10719F BDBED569-4797-4DF1-A0F4-6AAB3CD982D8 E8B1032C-EA38-4F05-BA0D-38AFFFC7BED3
M1 793D81CF-94F2-401A-BA57-92F5A7B2D0C5 B301B821-A1FF-4177-AEE7-76D212191A09 9DCAF9ED-07DC-4A11-8D7F-57B35C25682E 1FECB4D8-DB02-4DC6-A0A2-4F2EBAE1DC90 1E171933-4619-4E11-9A3F-F7608DF75F80 FABFCF23-3B69-468F-B69F-88F6DE6A72F2 10A1B5D5-9B99-4C35-A422-299274C87663
M2 073A0DAA-6AF3-43AB-8588-CEC1D06C72B9 5C22544A-7EE6-4342-B048-85BDC9FD1C3A 21E4AEA4-8DFA-4A89-87EB-49C32662AFE0 F5AB1C69-6EDB-4FF4-983F-18BD219EF322 00A15C55-8517-42AA-B614-E9B94910E393 7DF18680-E054-41AD-8BC1-D1AEF772440D 93296810-A885-4BE3-A3E7-6D5BEEA58F35
M3 8EC20E35-A176-4012-BC5E-935CFFF8708E 6E25E649-3F16-4E02-A733-19D2CDBF48F0 85BE263C-DBD7-4A20-BB59-AAB30ACAA65A EB344D84-9AFB-497E-A393-DC336BA19D2E EB9631B5-78F2-41C9-869B-9F39066F8104 74C1A8A3-306A-4EB7-A6B1-4F7E0EB9C5D6 2A488322-F2BA-4B5B-9748-0D474271808F
M4 D7AC3CCA-C797-4891-BE02-D94E43425B78 69CF1AB2-1976-4502-BF36-3FF5EA218861 8A107856-5554-42FB-B03E-39F5DBC370BA 0505E3EF-67EA-436B-97B2-0124C06EBD24 C4B1156A-380E-4F78-BDF5-A606A8083BF9 22838BEF-8BB2-4498-84A7-C5851F593DF1 16D9F66E-5EB9-4882-86FB-DCBF35E3C3E4
D1 E8034E78-7F5D-4C2E-B375-FC64B27BC917 125E5076-3810-47DD-B79F-674D7AD40C01 37CE84F3-28C3-443E-9E96-99CF82512B78 D03447BB-5D67-496B-8E87-E561075AD55C E929F9F4-4A8F-4326-A1B4-22849713DDAB 8FD4443E-F989-4FC4-A0C8-D5A2AF1F390B AF606853-7671-496A-8E4F-DF71F8EC918B
D2 5202B0CA-FC54-4496-8BCA-5EF66A818D29 0660B408-B3CF-4A94-85FC-2B1E0A45F4A2 - 91EBBBCC-DAD2-459C-BE2E-F6DE35CF9A28 - 46F890A9-2807-4EBB-B81D-B2AA78EC7F39";

/// Ailelerin bölümleri. `bölüm;b;x=yazı;kenar=genişlik:renk;f=dolgu`. Kenarlar: l r t b, içerideki
/// yatay h ve dikey v; genişlik EMU ya da `#n` (temanın n. çizgisi). Renk `A` vurgudur, `B` ondan
/// sonraki; `/t20` açma, `/s60` koyultma, `/a40` saydamlık. `F`: temanın n. dolgusu.
const FAMILIES: &str = "\
N|wholeTbl;x=tx1;lrtbhv=none;f=none
G|wholeTbl;x=tx1;lrtbhv=12700:tx1;f=none
T1|tblBg;F=2:A|wholeTbl;x=dk1;lrtbhv=#1:A;f=none|band1H;f=A/a40|band1V;tb=#1:A;f=A/a40|lastCol;b;l=#2:A;rtbh=#1:A;v=none|firstCol;b;r=#2:A;ltbh=#1:A;v=none|lastRow;b;lr=#1:A;tb=#2:A;hv=none;f=none|firstRow;b;x=lt1;lrt=#1:A;b=#2:lt1;hv=none;f=A
T2|tblBg;F=3:A|wholeTbl;x=lt1;lrtb=#1:A/t50;hv=none;f=none|band1H;f=lt1/a20|band1V;f=lt1/a20|lastCol;b;l=#2:lt1|firstCol;b;r=#2:lt1|lastRow;b;t=#2:lt1;f=none|firstRow;b;b=#3:lt1;f=none|seCell;lt=none|swCell;rt=none|neCell;b=none
L1|wholeTbl;x=tx1;lrhv=none;tb=12700:A;f=none|band1H;f=A/a20|band1V;f=A/a20|lastCol;b|firstCol;b|lastRow;b;t=12700:A;f=none|firstRow;b;b=12700:A;f=none
L2|wholeTbl;x=tx1;lrtb=#1:A;hv=none;f=none|band1H;tb=#1:A|band1V;lr=#1:A|band2V;lr=#1:A|lastCol;b|firstCol;b|lastRow;b;t=50800:A|firstRow;b;x=bg1;F=1:A
L3|wholeTbl;x=tx1;lrtbhv=12700:A;f=none|band1H;f=A/a20|band1V;f=A/a20|lastCol;b|firstCol;b|lastRow;b;t=50800:A;f=none|firstRow;b;b=25400:A;f=none
M1|wholeTbl;x=dk1;lrtbh=12700:A;v=none;f=lt1|band1H;f=A/t20|band1V;f=A/t20|lastCol;b;x=dk1|firstCol;b;x=dk1|lastRow;b;x=dk1;t=38100:A;f=lt1|firstRow;b;x=lt1;b=38100:A;f=A
M2|wholeTbl;x=dk1;lrtbhv=12700:lt1;f=A/t20|band1H;f=A/t40|band1V;f=A/t40|lastCol;b;x=lt1;f=A|firstCol;b;x=lt1;f=A|lastRow;b;x=lt1;t=38100:lt1;f=A|firstRow;b;x=lt1;b=38100:lt1;f=A
M3|wholeTbl;x=dk1;lrhv=none;tb=25400:dk1;f=lt1|band1H;f=dk1/t20|band1V;f=dk1/t20|lastCol;b;x=lt1;f=A|firstCol;b;x=lt1;f=A|lastRow;b;t=50800:dk1;f=lt1|firstRow;b;x=lt1;b=25400:dk1;f=A|seCell;b;x=dk1|swCell;b;x=dk1
M4|wholeTbl;x=dk1;lrtbhv=12700:A;f=A/t20|band1H;f=A/t40|band1V;f=A/t40|lastCol;b|firstCol;b|lastRow;b;t=25400:A;f=A/t20|firstRow;b;f=A/t20
D0|wholeTbl;x=lt1;lrtbhv=none;f=dk1/t20|band1H;f=dk1/t40|band1V;f=dk1/t40|lastCol;b;l=25400:lt1;f=dk1/t60|firstCol;b;r=25400:lt1;f=dk1/t60|lastRow;b;t=25400:lt1;f=dk1/t60|firstRow;b;b=25400:lt1;f=dk1
D1|wholeTbl;x=lt1;lrtbhv=none;f=A|band1H;f=A/s60|band1V;f=A/s60|lastCol;b;l=25400:lt1;f=A/s60|firstCol;b;r=25400:lt1;f=A/s60|lastRow;b;t=25400:lt1;f=A/s40|firstRow;b;b=25400:lt1;f=dk1
D2|wholeTbl;x=dk1;lrtbhv=none;f=A/t20|band1H;f=A/t40|band1V;f=A/t40|lastCol;b|firstCol;b|lastRow;b;t=50800:dk1;f=A/t20|firstRow;b;x=lt1;f=B";

/// Hazır stilin XML'i; bilinmeyen numara `None`.
fn builtin(id: &str) -> Option<String> {
    let id = id
        .trim_matches(['{', '}', ' ', '\n', '\r', '\t'])
        .to_uppercase();
    let (family, accent) = KNOWN.lines().find_map(|l| {
        let mut it = l.split(' ');
        let name = it.next()?;
        let i = it.position(|g| g == id)?;
        Some((name, i))
    })?;
    let family = if family == "D1" && accent == 0 {
        "D0"
    } else {
        family
    };
    let parts = FAMILIES
        .lines()
        .find_map(|l| l.split_once('|').filter(|f| f.0 == family))?
        .1;
    let shade = |c: &str| {
        let (name, how) = c.split_once('/').unwrap_or((c, ""));
        let name = match (name, accent) {
            ("A" | "B", 0) => "dk1".to_owned(),
            ("A", n) => format!("accent{n}"),
            ("B", n) => format!("accent{}", (n % 6) + 1),
            (n, _) => n.to_owned(),
        };
        let change = how.split_at_checked(1).map_or(String::new(), |(k, v)| {
            let tag = match k {
                "t" => "tint",
                "s" => "shade",
                _ => "alpha",
            };
            format!("<{tag} val=\"{v}000\"/>")
        });
        format!("<schemeClr val=\"{name}\">{change}</schemeClr>")
    };
    let mut out = String::from("<tblStyle>");
    for p in parts.split('|') {
        let mut fields = p.split(';');
        let name = fields.next()?;
        let (mut text, mut edges, mut inside) = (String::new(), String::new(), String::new());
        let mut bold = "";
        for f in fields {
            let Some((k, v)) = f.split_once('=') else {
                bold = " b=\"on\"";
                continue;
            };
            match k {
                "x" => text = shade(v),
                "f" if v == "none" => inside = "<fill><noFill/></fill>".into(),
                "f" => inside = format!("<fill><solidFill>{}</solidFill></fill>", shade(v)),
                "F" => {
                    let (n, c) = v.split_once(':')?;
                    inside = format!("<fillRef idx=\"{n}\">{}</fillRef>", shade(c));
                }
                sides => {
                    let line = match v.split_once(':') {
                        None => "<ln><noFill/></ln>".to_owned(),
                        Some((w, c)) => match w.strip_prefix('#') {
                            Some(n) => format!("<lnRef idx=\"{n}\">{}</lnRef>", shade(c)),
                            None => {
                                format!("<ln w=\"{w}\"><solidFill>{}</solidFill></ln>", shade(c))
                            }
                        },
                    };
                    for s in sides.chars() {
                        let tag = match s {
                            'l' => "left",
                            'r' => "right",
                            't' => "top",
                            'b' => "bottom",
                            'h' => "insideH",
                            _ => "insideV",
                        };
                        let _ = write!(edges, "<{tag}>{line}</{tag}>");
                    }
                }
            }
        }
        let _ = if name == "tblBg" {
            write!(out, "<tblBg>{inside}</tblBg>")
        } else {
            write!(
                out,
                "<{name}><tcTxStyle{bold}>{text}</tcTxStyle><tcStyle><tcBdr>{edges}</tcBdr>{inside}</tcStyle></{name}>"
            )
        };
    }
    out.push_str("</tblStyle>");
    Some(out)
}

/// Yazılmamış (`None`), kapatılmış (`Some(None)`) ya da çizgi.
type Side = Option<Option<Stroke>>;

struct Cell<'x> {
    node: Node<'x, 'x>,
    x: usize,
    y: usize,
    wide: usize,
    tall: usize,
    /// Üst, sağ, alt, sol; ikinci değer hücrenin kendi yazdığıdır.
    lines: [(Side, bool); 4],
}

impl Painter<'_, '_> {
    /// `f`: tablonun çerçevesi; satırların boyu ondan büyük olabilir.
    pub fn table(&mut self, t: Node, f: Frame) -> String {
        let props = t.kid("tblPr");
        let on = |k: &str| {
            props
                .and_then(|p| p.attr(k))
                .is_some_and(|v| matches!(v, "1" | "true"))
        };
        let id = props
            .and_then(|p| p.kid("tableStyleId"))
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim();
        let own = self
            .tables
            .into_iter()
            .flat_map(|r| r.children())
            .find(|s| s.local() == "tblStyle" && !id.is_empty() && s.attr("styleId") == Some(id));
        // Stili hiç söylenmemiş tablo ince siyah çizgilidir ("Stil yok, tablo kılavuzu").
        let bare = id.is_empty() && props.and_then(|p| p.kid("tableStyle")).is_none();
        let made = match own {
            None if bare => builtin(GRID),
            None => builtin(id),
            Some(_) => None,
        };
        let made = made.as_deref().and_then(|x| parse(x).ok());
        let style: Option<Node> = match (own, &made) {
            (Some(s), _) => Some(s),
            (None, Some(d)) => Some(d.root_element()),
            _ => props.and_then(|p| p.kid("tableStyle")),
        };
        let part = |name: &str| style.and_then(|s| s.kid(name));

        let mut widths: Vec<f64> = kids_of(t.kid("tblGrid"), "gridCol")
            .take(MAX_COLUMNS)
            .map(|c| super::emu(c.attr("w")).unwrap_or(0.0).clamp(0.5, 5000.0))
            .collect();
        let rows: Vec<Node> = t.kids("tr").take(MAX_ROWS).collect();
        // Sütunu yazılmamış hücreler kaybolmaz: çerçevede kalan yeri eşit bölüşürler.
        let most = rows.iter().map(|r| r.kids("tc").count()).max().unwrap_or(0);
        if most > MAX_COLUMNS || t.kids("tr").nth(MAX_ROWS).is_some() {
            self.warn.add(Warning::Shape);
        }
        let more = most.min(MAX_COLUMNS).saturating_sub(widths.len());
        if more > 0 {
            let left = f.w - widths.iter().sum::<f64>();
            widths.extend(std::iter::repeat_n((left / more as f64).max(36.0), more));
        }
        if widths.is_empty() || rows.is_empty() {
            return String::new();
        }
        let (nx, ny) = (widths.len(), rows.len());
        let heights: Vec<f64> = rows
            .iter()
            .map(|r| super::emu(r.attr("h")).unwrap_or(0.0).clamp(0.0, 5000.0))
            .collect();
        let rtl = on("rtl");

        // Birleşik hücrelerin kapladığı yerler; çakışan hücre atlanır.
        let mut taken = vec![false; nx * ny];
        let mut cells: Vec<Cell> = vec![];
        for (y, r) in rows.iter().enumerate() {
            for (x, c) in r.kids("tc").take(nx).enumerate() {
                let flag = |k: &str| matches!(c.attr(k), Some("1" | "true"));
                if flag("hMerge") || flag("vMerge") || taken[y * nx + x] {
                    continue;
                }
                let span = |k: &str| {
                    c.attr(k)
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .max(1)
                };
                let mut wide = span("gridSpan").min(nx - x);
                let tall = span("rowSpan").min(ny - y);
                while (0..tall).any(|j| (0..wide).any(|i| taken[(y + j) * nx + x + i])) {
                    wide -= 1;
                }
                for j in 0..tall {
                    for i in 0..wide {
                        taken[(y + j) * nx + x + i] = true;
                    }
                }
                cells.push(Cell {
                    node: c,
                    x: if rtl { nx - x - wide } else { x },
                    y,
                    wide,
                    tall,
                    lines: Default::default(),
                });
            }
        }

        let (first_row, last_row) = (on("firstRow"), on("lastRow"));
        let (first_col, last_col) = (on("firstCol"), on("lastCol"));
        let (band_row, band_col) = (on("bandRow"), on("bandCol"));
        let mut body = String::new();
        let mut looks = vec![];
        for c in &mut cells {
            let (top, bottom) = (c.y == 0, c.y + c.tall == ny);
            let (left, right) = if rtl {
                (c.x + c.wide == nx, c.x == 0)
            } else {
                (c.x == 0, c.x + c.wide == nx)
            };
            let col = if rtl { nx - c.x - c.wide } else { c.x };
            // Bölüm ve hücrenin o bölümün hangi kenarlarında durduğu: üst, sağ, alt, sol.
            let mut parts: Vec<(Node, [bool; 4])> = vec![];
            let mut add = |name: &str, edge: [bool; 4]| {
                parts.extend(part(name).map(|p| (p, edge)));
            };
            add("wholeTbl", [top, right, bottom, left]);
            let head_row = first_row && top;
            let foot_row = last_row && bottom;
            let head_col = first_col && left;
            let foot_col = last_col && right;
            if band_row && !head_row && !foot_row {
                let k = c.y - usize::from(first_row);
                let name = if k % 2 == 0 { "band1H" } else { "band2H" };
                add(name, [true, right, true, left]);
            }
            if band_col && !head_col && !foot_col {
                let k = col - usize::from(first_col).min(col);
                let name = if k % 2 == 0 { "band1V" } else { "band2V" };
                add(name, [top, true, bottom, true]);
            }
            if head_col {
                add("firstCol", [top, true, bottom, true]);
            }
            if foot_col {
                add("lastCol", [top, true, bottom, true]);
            }
            if head_row {
                add("firstRow", [true, right, true, left]);
            }
            if foot_row {
                add("lastRow", [true, right, true, left]);
            }
            for (name, is) in [
                ("nwCell", head_row && head_col),
                ("neCell", head_row && foot_col),
                ("swCell", foot_row && head_col),
                ("seCell", foot_row && foot_col),
            ] {
                if is {
                    add(name, [true; 4]);
                }
            }
            let mut paint = Fill::Unset;
            let mut run = Run::default();
            for (p, edge) in parts {
                if let Some(s) = p.kid("tcStyle") {
                    let b = s.kid("tcBdr");
                    let names = [
                        ["insideH", "top"],
                        ["insideV", "right"],
                        ["insideH", "bottom"],
                        ["insideV", "left"],
                    ];
                    for i in 0..4 {
                        let line = b.and_then(|b| b.kid(names[i][usize::from(edge[i])]));
                        if let Some(l) = line.and_then(|l| self.edge(l)) {
                            c.lines[i].0 = Some(l);
                        }
                    }
                    let f = match (s.kid("fill"), s.kid("fillRef")) {
                        (Some(f), _) => fill(f, self.kit.palette, None),
                        (_, Some(r)) => self.theme_fill(r),
                        _ => Fill::Unset,
                    };
                    if f != Fill::Unset {
                        paint = f;
                    }
                }
                if let Some(x) = p.kid("tcTxStyle") {
                    if let Some(r) = x.kid("fontRef") {
                        run.over(&self.font_ref(r));
                    }
                    let bold = |k: &str| match x.attr(k) {
                        Some("on") => Some(true),
                        Some("off") => Some(false),
                        _ => None,
                    };
                    run.over(&Run {
                        bold: bold("b"),
                        italic: bold("i"),
                        paint: color(x, self.kit.palette, None).map(|c| Fill::Paint(c.code())),
                        ..Default::default()
                    });
                }
            }
            let tc = c.node.kid("tcPr");
            for (i, k) in ["lnT", "lnR", "lnB", "lnL"].iter().enumerate() {
                let Some(l) = tc.and_then(|p| p.kid(k)) else {
                    continue;
                };
                // Rengi olmayan çizgi hiçbir şey söylemez.
                if fill(l, self.kit.palette, None) == Fill::Unset {
                    continue;
                }
                c.lines[i] = (Some(lines(&[Some(l)], self.kit.palette, None, None)), true);
            }
            if let Some(p) = tc {
                let size = Frame {
                    w: widths[col..col + c.wide].iter().sum(),
                    h: heights[c.y..c.y + c.tall].iter().sum(),
                    ..Default::default()
                };
                let own = match p.kid("blipFill") {
                    Some(b) => self.blip_paint(b, size).map_or(Fill::Unset, Fill::Paint),
                    None => fill(p, self.kit.palette, None),
                };
                if own != Fill::Unset {
                    paint = own;
                }
            }
            looks.push((paint, run));
        }
        settle(&mut cells, nx, ny);

        for (c, (paint, run)) in cells.iter().zip(looks) {
            if !self.pkg.budget.fits(body.len()) {
                self.failed = Some(crate::OfficeError::TooLarge);
                return String::new();
            }
            let tc = c.node.kid("tcPr");
            let pad = [
                margin(tc, "marT", 3.6),
                margin(tc, "marR", 7.2),
                margin(tc, "marB", 3.6),
                margin(tc, "marL", 7.2),
            ];
            let col = if rtl { nx - c.x - c.wide } else { c.x };
            let wide: f64 = widths[col..col + c.wide].iter().sum();
            let tall: f64 = heights[c.y..c.y + c.tall].iter().sum();
            let vert = tc.and_then(|p| p.attr("vert")).unwrap_or("horz");
            let turn = match vert {
                "vert270" => -90.0,
                "vert" | "eaVert" | "mongolianVert" => 90.0,
                _ => 0.0,
            };
            let (iw, ih) = (
                (wide - pad[1] - pad[3]).max(2.0),
                (tall - pad[0] - pad[2]).max(2.0),
            );
            let mut levels = (*self.styles.table).clone();
            levels.run_over(&run);
            let text = c.node.kid("txBody");
            let width = if turn == 0.0 { iw } else { ih };
            let (code, _) = text.map_or_else(Default::default, |t| {
                self.paragraphs(t, &levels, (1.0, 0.0), width, false, false)
            });
            let anchor = match tc.and_then(|p| p.attr("anchor")) {
                Some("ctr") => "horizon",
                Some("b") => "bottom",
                _ => "top",
            };
            let code = if turn == 0.0 {
                code
            } else {
                let inner = format!(
                    "block(width: {}, height: {}, place(left + {anchor}, block(width: 100%)[{code}]))",
                    pt(ih),
                    pt(iw)
                );
                format!(
                    "#block(width: {}, height: {}, place(center + horizon, {}))",
                    pt(iw),
                    pt(ih),
                    turned(turn, ih, iw, &inner)
                )
            };
            let _ = write!(
                body,
                "table.cell(x: {}, y: {}, colspan: {}, rowspan: {}, align: {anchor} + left, inset: (top: {}, right: {}, bottom: {}, left: {})",
                c.x + 1, c.y, c.wide, c.tall,
                pt(pad[0]), pt(pad[1]), pt(pad[2]), pt(pad[3])
            );
            if let Some(p) = paint.paint() {
                let _ = write!(body, ", fill: {p}");
            }
            let strokes: Vec<String> = ["top", "right", "bottom", "left"]
                .iter()
                .zip(&c.lines)
                .filter_map(|(n, l)| Some(format!("{n}: {}", l.0.as_ref()?.as_ref()?.code)))
                .collect();
            if !strokes.is_empty() {
                let _ = write!(body, ", stroke: ({})", strokes.join(", "));
            }
            let _ = writeln!(body, ")[{code}],");
        }
        // Sıfır genişlikli sütun satırların en az yüksekliğini tutar.
        for (y, h) in heights.iter().enumerate() {
            let _ = write!(
                body,
                "table.cell(x: 0, y: {y}, inset: 0pt)[#block(height: {}, width: 0pt)],",
                pt(*h)
            );
        }
        let mut shown = widths.clone();
        if rtl {
            shown.reverse();
        }
        let columns: String = shown.iter().map(|w| format!("{}, ", pt(*w))).collect();
        let total: f64 = widths.iter().sum();
        let back = part("tblBg")
            .and_then(|b| match (b.kid("fill"), b.kid("fillRef")) {
                (Some(f), _) => fill(f, self.kit.palette, None).paint().map(str::to_owned),
                (_, Some(r)) => self.theme_fill(r).paint().map(str::to_owned),
                _ => None,
            })
            .or_else(|| {
                props.and_then(|p| fill(p, self.kit.palette, None).paint().map(str::to_owned))
            })
            .map_or(String::new(), |p| format!(", fill: {p}"));
        // Satırları uzayan tablo çerçevesinde bitmez; motor son satırı kesmesin diye yer sınırsızdır.
        format!(
            "#place(top + left, block(height: 10000pt, block(width: {}{back})[{SET}#table(columns: (0pt, {columns}), stroke: none, inset: 0pt, gutter: 0pt, {body})]))",
            pt(total)
        )
    }

    fn theme_fill(&self, r: Node) -> Fill {
        let p = self.kit.palette;
        let c = color(r, p, None);
        let idx = r.attr("idx").and_then(|i| i.parse().ok()).unwrap_or(0);
        let found = p.art.fill(idx).and_then(|t| parse(t).ok());
        match found.map_or(Fill::Unset, |d| fill(d.root_element(), p, c.as_ref())) {
            // Temanın resimli dolgusu tabloda düz renge iner.
            Fill::Unset if idx > 0 => c.map_or(Fill::Unset, |c| Fill::Paint(c.code())),
            f => f,
        }
    }

    /// `tcBdr`in bir kenarı: `ln` ya da temanın çizgisi.
    fn edge(&self, n: Node) -> Side {
        let p = self.kit.palette;
        if let Some(l) = n.kid("ln") {
            if fill(l, p, None) == Fill::Unset {
                return None;
            }
            return Some(lines(&[Some(l)], p, None, None));
        }
        let r = n.kid("lnRef")?;
        let c = color(r, p, None);
        let doc = parse(p.art.line(r.attr("idx")?.parse().ok()?)?).ok()?;
        let l = doc.root_element().kid("ln");
        Some(lines(&[l], p, None, c.as_ref()))
    }
}

/// Ortak kenarda tek çizgi kalır: hücrenin kendi yazdığı stilden, sonraki hücre öncekinden üstündür.
fn settle(cells: &mut [Cell], nx: usize, ny: usize) {
    let mut at = vec![usize::MAX; nx * ny];
    for (i, c) in cells.iter().enumerate() {
        for y in c.y..c.y + c.tall {
            for x in c.x..c.x + c.wide {
                at[y * nx + x] = i;
            }
        }
    }
    for i in 0..cells.len() {
        let c = &cells[i];
        let below = (c.y + c.tall < ny).then(|| ((c.y + c.tall) * nx + c.x, 2, 0));
        let beside = (c.x + c.wide < nx).then(|| (c.y * nx + c.x + c.wide, 1, 3));
        for (key, mine, theirs) in [below, beside].into_iter().flatten() {
            let j = at[key];
            if j == usize::MAX || j == i {
                continue;
            }
            let (a, b) = (cells[i].lines[mine].clone(), cells[j].lines[theirs].clone());
            let shown = |s: &Side| s.as_ref().and_then(Option::as_ref).map_or(0.0, |l| l.width);
            let win = match (a.1, b.1) {
                (true, false) => a,
                (false, true) => b,
                (true, true) if shown(&b.0) == 0.0 => a,
                (true, true) => b,
                _ if shown(&a.0) > shown(&b.0) => a,
                _ => b,
            };
            cells[i].lines[mine] = win.clone();
            cells[j].lines[theirs] = win;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_styles_are_well_formed() {
        let mut count = 0;
        for id in KNOWN.lines().flat_map(|l| l.split(' ').skip(1)) {
            if id == "-" {
                continue;
            }
            count += 1;
            let xml = builtin(&format!("{{{id}}}")).unwrap();
            let doc = parse(&xml).unwrap_or_else(|_| panic!("{id}: {xml}"));
            let whole = doc.root_element().kid("wholeTbl").unwrap();
            assert!(
                whole.kid("tcStyle").is_some() && !xml.contains("\"A\""),
                "{xml}"
            );
        }
        assert_eq!(count, 74);
        // En çok kullanılan: Orta Stil 2 - Vurgu 1.
        let xml = builtin("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}").unwrap();
        assert!(
            xml.contains(r#"<firstRow><tcTxStyle b="on"><schemeClr val="lt1"></schemeClr>"#),
            "{xml}"
        );
        assert!(xml.contains(r#"<schemeClr val="accent1"><tint val="40000"/></schemeClr>"#));
        assert_eq!(builtin("{00000000-0000-0000-0000-000000000000}"), None);
    }
}
