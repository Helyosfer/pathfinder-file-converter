//! Resimlerin sayfada kapladığı alan: içerik akışları (ve iç içe form nesneleri) yürütülerek
//! her resim çiziminde geçerli dönüşüm matrisi (CTM) bulunur. Resim birim kareye çizilir; CTM
//! bu kareyi sayfaya taşır. Buradan resmin etkin çözünürlüğü (dpi) çıkar: çözünürlük düşürmenin
//! tabanı buna göre konur.
//!
//! Yalnızca konum işleçleri (`q`, `Q`, `cm`, `Do`) izlenir; metin ve çizim işleçleri atlanır.

use std::collections::HashMap;

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};

use super::doc::MAX_STREAM;

/// Bir resmin en büyük çizildiği boyut (punto; 72 punto = 1 inç).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Placement {
    pub w_pt: f64,
    pub h_pt: f64,
}

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
/// İç içe form nesnelerinde inilecek en büyük derinlik.
const MAX_DEPTH: usize = 12;
/// Bütün belgede yürütülecek en çok işleç (bozuk ya da kasıtlı dev içeriklere karşı).
const MAX_OPS: usize = 5_000_000;

/// Belgedeki her resmin (nesne kimliğiyle) en büyük çizildiği boyut. Hiç çizilmeyen ya da
/// çizimi bulunamayan resimler listede olmaz.
pub(super) fn collect(doc: &Document) -> HashMap<ObjectId, Placement> {
    let mut w = Walker {
        doc,
        out: HashMap::new(),
        ops: 0,
    };
    for page in doc.page_iter() {
        let Ok(content) = doc.get_page_content_with_limit(page, MAX_STREAM) else {
            continue;
        };
        let res = page_resources(doc, page);
        w.run(&content, res, IDENTITY, 0);
    }
    w.out
}

/// Sayfanın kaynak sözlüğü: sayfada yoksa sayfa ağacında yukarı doğru ilk bulunan.
fn page_resources(doc: &Document, page: ObjectId) -> Option<&Dictionary> {
    let mut node = doc.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Ok(r) = node.get(b"Resources") {
            return deref_dict(doc, r);
        }
        let parent = node.get(b"Parent").and_then(Object::as_reference).ok()?;
        node = doc.get_dictionary(parent).ok()?;
    }
    None
}

fn deref_dict<'a>(doc: &'a Document, o: &'a Object) -> Option<&'a Dictionary> {
    match o {
        Object::Dictionary(d) => Some(d),
        Object::Reference(id) => match doc.get_object(*id).ok()? {
            Object::Dictionary(d) => Some(d),
            _ => None,
        },
        _ => None,
    }
}

struct Walker<'a> {
    doc: &'a Document,
    out: HashMap<ObjectId, Placement>,
    ops: usize,
}

impl<'a> Walker<'a> {
    fn run(&mut self, content: &[u8], res: Option<&'a Dictionary>, base: Matrix, depth: usize) {
        let mut ctm = base;
        let mut stack: Vec<Matrix> = Vec::new();
        for op in Content::decode_iter(content) {
            let Ok(op) = op else { break };
            self.ops += 1;
            if self.ops > MAX_OPS {
                return;
            }
            match op.operator.as_str() {
                "q" => stack.push(ctm),
                "Q" => ctm = stack.pop().unwrap_or(base),
                "cm" => {
                    if let Some(m) = matrix(&op.operands) {
                        ctm = mul(&m, &ctm);
                    }
                }
                "Do" => {
                    let Some(name) = op.operands.first().and_then(|n| n.as_name().ok()) else {
                        continue;
                    };
                    self.draw(name, res, &ctm, depth);
                }
                _ => {}
            }
        }
    }

    fn draw(&mut self, name: &[u8], res: Option<&'a Dictionary>, ctm: &Matrix, depth: usize) {
        let doc = self.doc;
        let Some(xobjects) = res
            .and_then(|r| r.get(b"XObject").ok())
            .and_then(|x| deref_dict(doc, x))
        else {
            return;
        };
        let Ok(id) = xobjects.get(name).and_then(Object::as_reference) else {
            return;
        };
        let Ok(s) = doc.get_object(id).and_then(Object::as_stream) else {
            return;
        };
        match s.dict.get(b"Subtype").and_then(Object::as_name) {
            Ok(b"Image") => {
                let w_pt = ctm[0].hypot(ctm[1]);
                let h_pt = ctm[2].hypot(ctm[3]);
                if !(w_pt.is_finite() && h_pt.is_finite()) {
                    return;
                }
                let e = self.out.entry(id).or_insert(Placement {
                    w_pt: 0.0,
                    h_pt: 0.0,
                });
                // Birden çok yerde çizilen resimde en büyük çizim (en çok ayrıntı isteyen) esas.
                if w_pt * h_pt > e.w_pt * e.h_pt {
                    *e = Placement { w_pt, h_pt };
                }
            }
            Ok(b"Form") if depth < MAX_DEPTH => {
                let m = s
                    .dict
                    .get(b"Matrix")
                    .ok()
                    .and_then(|m| m.as_array().ok())
                    .and_then(|a| matrix(a))
                    .unwrap_or(IDENTITY);
                let inner = s
                    .dict
                    .get(b"Resources")
                    .ok()
                    .and_then(|r| deref_dict(doc, r))
                    .or(res);
                let Ok(content) = s.decompressed_content_with_limit(MAX_STREAM) else {
                    return;
                };
                self.run(&content, inner, mul(&m, ctm), depth + 1);
            }
            _ => {}
        }
    }
}

fn matrix(ops: &[Object]) -> Option<Matrix> {
    if ops.len() != 6 {
        return None;
    }
    let mut m = [0.0; 6];
    for (v, o) in m.iter_mut().zip(ops) {
        *v = o.as_float_f64().ok()?;
    }
    m.iter().all(|v| v.is_finite()).then_some(m)
}

/// `a × b` (PDF'in satır vektörü düzeni: önce `a`, sonra `b` uygulanır).
fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_product_scales_and_translates() {
        // Önce 2 kat büyüt, sonra (10, 20) taşı.
        let m = mul(
            &[2.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            &[1.0, 0.0, 0.0, 1.0, 10.0, 20.0],
        );
        assert_eq!(m, [2.0, 0.0, 0.0, 2.0, 10.0, 20.0]);
        // Döndürülmüş çizimde kenar uzunlukları korunur.
        let r = mul(&[0.0, 300.0, -200.0, 0.0, 0.0, 0.0], &IDENTITY);
        assert_eq!((r[0].hypot(r[1]), r[2].hypot(r[3])), (300.0, 200.0));
    }
}
