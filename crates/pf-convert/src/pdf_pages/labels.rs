//! Sayfa etiketleri (okuyucunun gösterdiği "iv", "12" gibi numaralar): her sayfa kaynaktaki
//! etiketini korur.

use lopdf::{Dictionary, Document, Object};

use super::source::{get, get_dict, tree_pairs};

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Label {
    /// `D`, `r`, `R`, `a`, `A`; yoksa yalnızca ön ek yazılır.
    style: Option<Vec<u8>>,
    prefix: Option<Object>,
    number: i64,
}

impl Label {
    /// Etiketsiz belgenin sayfası: 1'den başlayan sıra numarası.
    pub fn plain(page: usize) -> Self {
        Label {
            style: Some(b"D".to_vec()),
            prefix: None,
            number: page as i64 + 1,
        }
    }
}

/// Belgenin etiketleri: (başladığı sayfa, ilk etiket), sayfaya göre sıralı.
pub(super) fn read(doc: &Document) -> Vec<(i64, Label)> {
    let Some(root) = doc
        .catalog()
        .ok()
        .and_then(|c| get_dict(doc, c, b"PageLabels"))
    else {
        return vec![];
    };
    let mut out: Vec<(i64, Label)> = tree_pairs(doc, root, b"Nums")
        .into_iter()
        .filter_map(|(k, v)| {
            let start = k.as_i64().ok()?;
            let d = doc.dereference(v).ok()?.1.as_dict().ok()?;
            let number = match get(doc, d, b"St") {
                Some(Object::Integer(n)) => *n,
                _ => 1,
            };
            let label = Label {
                style: get(doc, d, b"S")
                    .and_then(|s| s.as_name().ok())
                    .map(<[u8]>::to_vec),
                prefix: get(doc, d, b"P")
                    .filter(|p| matches!(p, Object::String(..)))
                    .cloned(),
                number,
            };
            Some((start, label))
        })
        .collect();
    out.sort_by_key(|r| r.0);
    out
}

pub(super) fn at(ranges: &[(i64, Label)], page: usize) -> Label {
    let next = ranges.partition_point(|r| r.0 <= page as i64);
    match ranges[..next].last() {
        Some((start, first)) => Label {
            number: (first.number).saturating_add((page as i64).saturating_sub(*start)),
            ..first.clone()
        },
        None => Label::plain(page),
    }
}

/// Etiket sözlüğü; art arda gelen etiketler tek girdidir.
pub(super) fn write(labels: &[Label]) -> Dictionary {
    let mut nums = Vec::new();
    let mut expected: Option<Label> = None;
    for (i, l) in labels.iter().enumerate() {
        if expected.as_ref() != Some(l) {
            let mut d = Dictionary::new();
            if let Some(s) = &l.style {
                d.set("S", Object::Name(s.clone()));
            }
            if let Some(p) = &l.prefix {
                d.set("P", p.clone());
            }
            if l.number != 1 && l.style.is_some() {
                d.set("St", l.number.max(1));
            }
            nums.push(Object::Integer(i as i64));
            nums.push(Object::Dictionary(d));
        }
        expected = Some(Label {
            number: l.number.saturating_add(1),
            ..l.clone()
        });
    }
    let mut out = Dictionary::new();
    out.set("Nums", Object::Array(nums));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(style: &str, number: i64) -> Label {
        Label {
            style: Some(style.as_bytes().to_vec()),
            prefix: None,
            number,
        }
    }

    #[test]
    fn runs_continue_until_the_numbering_breaks() {
        let ranges = vec![(0, label("r", 1)), (4, label("D", 1))];
        assert_eq!(at(&ranges, 3), label("r", 4));
        assert_eq!(at(&ranges, 6), label("D", 3));
        // iii, iv, 1, 2, sonra 1. sayfa: üç ayrı koşu.
        let kept: Vec<Label> = [2, 3, 4, 5, 0].iter().map(|&p| at(&ranges, p)).collect();
        let d = write(&kept);
        let nums = d.get(b"Nums").unwrap().as_array().unwrap();
        let starts: Vec<i64> = nums
            .iter()
            .step_by(2)
            .map(|n| n.as_i64().unwrap())
            .collect();
        assert_eq!(starts, [0, 2, 4]);
        assert_eq!(
            nums[1].as_dict().unwrap().get(b"St").unwrap(),
            &Object::Integer(3)
        );
        assert_eq!(at(&[], 6), Label::plain(6));
        // Bozuk belgede aralığın başı herhangi bir sayı olabilir.
        let odd = [(i64::MIN, label("D", 1)), (i64::MAX, label("r", 1))];
        assert_eq!(at(&odd, 3), label("D", i64::MAX));
    }
}
