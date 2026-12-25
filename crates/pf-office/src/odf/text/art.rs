//! Hesap tablosunun çizimleri. Şekil, grafik ve resimleri Word motoru çizer: her biri kendi
//! sayfasına konur, hesap tablosu o sayfayı yerine yerleştirir.

use std::fmt::Write as _;

use roxmltree::Node;

use super::super::shape::Rect;
use super::super::style::{Scope, Styles};
use super::super::{Converted, Files};
use super::frame::{Item, EMU};
use super::{Env, Place, Settings, Writer, NS};
use crate::warning::Warning;
use crate::OfficeError;

/// Çizimin çevresinde kalan boşluk: kalın çizgiler ve ok uçları kesilmesin.
pub(crate) const MARGIN: f64 = 20.0;

/// Çizimin yeri ve boyutu; boyutsuz çizim 0 döner.
pub(crate) fn extent(n: Node) -> Rect {
    if n.tag_name().name() == "g" {
        let b = super::frame::around(n, 0);
        return Rect {
            x: b[0],
            y: b[1],
            w: b[2] - b[0],
            h: b[3] - b[1],
            ..Default::default()
        };
    }
    super::super::shape::place(n)
}

/// Her çizim için bir sayfa; çizilemeyenin sayfası boş kalır.
pub(crate) fn drawings<'a>(
    src: &'a (dyn Files + 'a),
    st: Styles<'a>,
    list: &[Node<'a, 'a>],
) -> Result<Converted, OfficeError> {
    let mut w = Writer::new(src, st, Settings::read(None));
    w.loose = true;
    let env = Env::new(Scope::Body, Place::Box);
    let mut xml = format!("<w:document {NS}><w:body>");
    for (i, n) in list.iter().enumerate() {
        let mut r = extent(*n);
        let b = r.bounds();
        let at = (r.x - b[0] + MARGIN, r.y - b[1] + MARGIN);
        if n.tag_name().name() != "g" {
            (r.x, r.y) = (0.0, 0.0);
        }
        let gs = w.graphic(*n, Scope::Body);
        let shape = match w.item(*n, &gs, r, &env, 0) {
            Ok(Some(Item::Shape(x, grow))) => Some((x, grow)),
            Ok(Some(Item::Math(_))) => {
                w.warn.add(Warning::Equation);
                None
            }
            Ok(None) => None,
            Err(OfficeError::TooLarge) => return Err(OfficeError::TooLarge),
            Err(_) => {
                w.warn.add(Warning::Shape);
                None
            }
        };
        xml.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/>");
        let sect = format!(
            "<w:sectPr><w:pgSz w:w=\"{:.1}\" w:h=\"{:.1}\"/><w:pgMar w:top=\"0\" w:right=\"0\" w:bottom=\"0\" w:left=\"0\" w:header=\"0\" w:footer=\"0\"/></w:sectPr>",
            (b[2] - b[0] + 2.0 * MARGIN) * 20.0,
            (b[3] - b[1] + 2.0 * MARGIN) * 20.0
        );
        let last = i + 1 == list.len();
        if !last {
            xml += &sect;
        }
        xml.push_str("</w:pPr>");
        if let Some((x, grow)) = shape {
            let _ = write!(
                xml,
                "<w:r><w:drawing><wp:anchor behindDoc=\"0\"><wp:positionH relativeFrom=\"page\"><wp:posOffset>{:.0}</wp:posOffset></wp:positionH><wp:positionV relativeFrom=\"page\"><wp:posOffset>{:.0}</wp:posOffset></wp:positionV><wp:extent cx=\"{:.0}\" cy=\"{:.0}\"{}/><wp:wrapNone/><wp:docPr id=\"{i}\" name=\"\"/><a:graphic><a:graphicData>{x}</a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>",
                at.0 * EMU,
                at.1 * EMU,
                r.w * EMU,
                r.h * EMU,
                if grow { " pfGrow=\"1\"" } else { "" }
            );
        }
        xml.push_str("</w:p>");
        if last {
            xml += &sect;
        }
    }
    xml.push_str("</w:body></w:document>");
    w.pack.xml("word/document.xml", &xml)?;
    let set = w.settings();
    w.pack.xml("word/settings.xml", &set)?;
    w.finish(None)
}
