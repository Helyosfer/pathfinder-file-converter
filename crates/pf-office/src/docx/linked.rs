//! ODT çerçevelerinin yazısı: bağlı, sütunlu ya da boyu sabit çerçeve (`odf::text` yazar).
//!
//! Bağlı çerçevelerin tek yazısı vardır; ilk çerçevede durur, sığmayan sıradakine geçer. Yazıyı
//! çerçevelere motor böler (vendor/typst-layout, `chain.rs`).

use std::fmt::Write;

use roxmltree::Node;

use super::body::{flatten, Env, Gap, Writer};
use crate::typeset::pt;
use crate::xml::{real, NodeExt};
use crate::OfficeError;

/// `wps:bodyPr` üstündeki `pfChain="sıra yer genişlik boy boy …"` ve `pfCols="sayı ara"`.
#[derive(Debug, PartialEq)]
pub(super) struct Linked {
    /// Zincirin sırası ve çerçevenin zincirdeki yeri; tek çerçevede yok.
    chain: Option<(usize, usize)>,
    /// Zincirin bütün çerçevelerinde yazının genişliği.
    width: Option<f64>,
    /// Zincirdeki çerçevelerin yazıya kalan boyu; büyüyen son çerçevede `auto`.
    heights: Vec<String>,
    columns: usize,
    gap: f64,
}

impl Linked {
    /// Ayar yoksa ve çerçeve büyüyorsa (`clips` değil) `None`.
    pub fn read(body: Option<Node>, clips: bool) -> Option<Self> {
        let b = body?;
        let (columns, gap) = b
            .attr("pfCols")
            .and_then(|v| {
                let (n, gap) = v.split_once(' ')?;
                Some((n.parse().ok()?, real(gap)?))
            })
            .unwrap_or((1, 0.0));
        let mut out = Linked {
            chain: None,
            width: None,
            heights: vec!["auto".into()],
            columns,
            gap,
        };
        if let Some(v) = b.attr("pfChain") {
            let mut v = v.split(' ');
            let mut whole = || v.next()?.parse().ok();
            out.chain = Some((whole()?, whole()?));
            out.width = v.next().and_then(real);
            out.heights = v.map(str::to_owned).collect();
        }
        (clips || out.chain.is_some() || columns > 1).then_some(out)
    }
}

impl Writer<'_, '_> {
    /// Kutunun yazısı; Typst ifadesi. Yazı yoksa `None`. `height`: boyu sabit çerçevenin yazı alanı.
    pub(super) fn frame_text(
        &mut self,
        text: Option<Node>,
        link: &Linked,
        (width, height): (f64, Option<f64>),
        anchor: Option<&str>,
        env: &Env,
    ) -> Result<Option<String>, OfficeError> {
        if env.depth > 12 {
            return Err(OfficeError::Decode);
        }
        let width = link.width.unwrap_or(width).max(1.0);
        let (id, index) = link.chain.unwrap_or_default();
        let mut body = format!("linked{id}");
        if link.chain.is_none() || index == 0 {
            let mut inner = env.clone();
            inner.depth += 1;
            let n = link.columns as f64;
            inner.width = ((width - link.gap * (n - 1.0)) / n).max(1.0);
            inner.para = self.styles.para.clone();
            inner.run = self.styles.run.clone();
            inner.table = None;
            let mut nodes = vec![];
            if let Some(t) = text {
                flatten(t, &mut nodes);
            }
            let mut gap = Gap::start();
            let code = self.story(&nodes, &inner, &mut gap)?;
            let empty = !["#r", "#box", "table(", "#place"]
                .iter()
                .any(|k| code.contains(k));
            if link.chain.is_none() {
                if empty && height.is_some() {
                    return Ok(None);
                }
                body = format!("[{code}]");
            } else {
                self.linked.insert(id, code);
            }
        } else {
            self.linked.entry(id).or_default();
        }
        let align = match anchor {
            Some("ctr") => "0.5",
            Some("b") => "1",
            _ => "0",
        };
        let mut head = match link.chain {
            Some((id, index)) => format!("{id} {index}"),
            None => "- 0".to_owned(),
        };
        let _ = write!(head, " {} {:.2} {align}", link.columns, link.gap);
        match height.filter(|_| link.chain.is_none()) {
            Some(h) => {
                let _ = write!(head, ";{h:.2}");
            }
            None => link.heights.iter().for_each(|h| head += &format!(";{h}")),
        }
        let height = height.map_or("auto".to_owned(), pt);
        Ok(Some(format!(
            "block(width: {}, height: {height}, breakable: false, {{ metadata(\"pf-chain {head}\"); {body} }})",
            pt(width)
        )))
    }

    /// Bağlı çerçevelerin yazılarını tanımlar; bütün belge yazıldıktan sonra çağrılır.
    pub fn define_linked(&mut self) {
        for (id, code) in std::mem::take(&mut self.linked) {
            let _ = writeln!(self.run_defs, "#let linked{id} = [{code}]");
        }
    }
}
