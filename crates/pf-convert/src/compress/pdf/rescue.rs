//! Hasarlı belgede okunamayan nesneleri kurtarma. `lopdf` kurala aykırı bir sözlüğü (kaçışsız boşluklu
//! ad, fazladan parantez) ya da yeri yanlış yazılmış nesneyi atlar; nesne o zaman yok sayılır ve
//! yeniden yazılan belgede yazı tipi ya da sayfa sessizce kaybolurdu.

use std::collections::HashSet;

use hayro::hayro_syntax::object::{MaybeRef, Object as Lax, ObjectIdentifier};
use hayro::hayro_syntax::Pdf;
use lopdf::xref::XrefEntry;
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, Stream};

/// Tablo, bundan çok nesneli belgede yeniden kurulmaz: `lopdf`'in taraması nesne sayısının karesiyle
/// uzar (65 bin nesnede bir dakikayı aştı).
const MAX_REBUILD: usize = 20_000;
const MAX_DEPTH: usize = 64;

/// Çapraz başvuru tablosunda yeri yazılı olduğu hâlde okunamamış nesneler.
pub(super) fn lost(doc: &Document) -> Vec<ObjectId> {
    doc.reference_table
        .entries
        .iter()
        .filter_map(|(&n, e)| match e {
            XrefEntry::Normal { generation, .. } => Some((n, *generation)),
            XrefEntry::Compressed { .. } => Some((n, 0)),
            _ => None,
        })
        .filter(|id| !doc.objects.contains_key(id))
        .collect()
}

/// Yarım okunmuş akışlar: uzunluğu yazılmamış ya da okunamamış olanı `lopdf` boş bırakır; `stream`
/// sözcüğünden sonrası kurala aykırıysa akışı sıradan bir sözlük sayar.
fn half_read(doc: &Document) -> Vec<ObjectId> {
    doc.objects
        .iter()
        .filter(|(_, o)| match o {
            Object::Stream(s) => s.content.is_empty() && s.start_position.is_some(),
            Object::Dictionary(d) => d.has(b"Length"),
            _ => false,
        })
        .map(|(&id, _)| id)
        .collect()
}

/// Sayfa ağacı hiçbir yerde tanımlanmamış bir nesneye başvuruyor mu: tablo eksik kalmış olabilir.
fn missing_page(doc: &Document) -> bool {
    let root = doc.catalog().ok().and_then(|c| c.get(b"Pages").ok());
    let mut todo: Vec<ObjectId> = root
        .and_then(|r| r.as_reference().ok())
        .into_iter()
        .collect();
    let mut seen = HashSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(o) = doc.objects.get(&id) else {
            return true;
        };
        let kids = o.as_dict().and_then(|d| d.get_deref(b"Kids", doc));
        if let Ok(Object::Array(kids)) = kids {
            todo.extend(kids.iter().filter_map(|k| k.as_reference().ok()));
        }
    }
    false
}

/// Okunamayan nesneleri önce daha hoşgörülü ikinci okuyucudan alır, kalanlar için dosyayı baştan
/// tarar. Yalnızca eksikler eklenir: tarama, tablonun bildiği bir nesneyi atlayabilir. Kurtarılamayan
/// nesne tabloda durur, "yok" sayılmaz.
pub(super) fn rescue(mut doc: Document, data: &[u8], opts: LoadOptions) -> Document {
    let half = half_read(&doc);
    let missing = lost(&doc);
    // İkisinin de akış olarak açamadığı "sözlük": içeriği sessizce kaybolmasın, okunamamış sayılır.
    let mut hopeless = Vec::new();
    if !(half.is_empty() && missing.is_empty()) {
        if let Ok(pdf) = Pdf::new(data.to_vec()) {
            let get = |id: ObjectId| {
                let id = ObjectIdentifier::new(id.0, i32::from(id.1));
                plain(&pdf.xref().get::<Lax<'_>>(id)?, MAX_DEPTH)
            };
            for id in half {
                match get(id) {
                    Some(o @ Object::Stream(_)) => {
                        doc.objects.insert(id, o);
                    }
                    None if doc.get_dictionary(id).is_ok() => hopeless.push(id),
                    _ => {}
                }
            }
            for id in missing {
                if let Some(o) = get(id).filter(|o| !o.is_null()) {
                    doc.objects.insert(id, o);
                }
            }
        }
    }
    if doc.reference_table.entries.len() <= MAX_REBUILD
        && (!lost(&doc).is_empty() || missing_page(&doc))
    {
        let opts = LoadOptions {
            force_reconstruct: true,
            ..opts
        };
        if let Ok(again) = Document::load_mem_with_options(data, opts) {
            for (id, o) in again.objects {
                // Belgeden silinmiş nesne geri gelmez.
                let deleted = matches!(
                    doc.reference_table.get(id.0),
                    Some(XrefEntry::Free | XrefEntry::UnusableFree)
                );
                if !deleted {
                    doc.objects.entry(id).or_insert(o);
                }
            }
        }
    }
    for id in hopeless {
        doc.objects.remove(&id);
    }
    if let Some((last, _)) = doc.objects.last_key_value() {
        doc.max_id = doc.max_id.max(last.0);
    }
    doc
}

fn plain(o: &Lax<'_>, depth: usize) -> Option<Object> {
    let depth = depth.checked_sub(1)?;
    let inner = |o: MaybeRef<Lax<'_>>| match o {
        MaybeRef::Ref(r) => Some(Object::Reference((
            r.obj_number,
            u16::try_from(r.gen_number).ok()?,
        ))),
        MaybeRef::NotRef(o) => plain(&o, depth),
    };
    let dict = |d: &hayro::hayro_syntax::object::Dict<'_>| {
        d.entries()
            .map(|(k, v)| Some((k.as_ref().to_vec(), inner(v)?)))
            .collect::<Option<Dictionary>>()
    };
    Some(match o {
        Lax::Null(_) => Object::Null,
        Lax::Boolean(b) => Object::Boolean(*b),
        Lax::Number(n) => {
            let f = n.as_f64();
            if f.fract() == 0.0 && f.abs() < 9e15 {
                Object::Integer(f as i64)
            } else {
                Object::Real(f)
            }
        }
        Lax::String(s) => Object::String(s.as_bytes().to_vec(), Default::default()),
        Lax::Name(n) => Object::Name(n.as_ref().to_vec()),
        Lax::Array(a) => Object::Array(a.raw_iter().map(inner).collect::<Option<_>>()?),
        Lax::Dict(d) => Object::Dictionary(dict(d)?),
        Lax::Stream(s) => Object::Stream(Stream::new(dict(s.dict())?, s.raw_data().into_owned())),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tek sayfalık belge; 4. nesne verilen metin, tablo doğru.
    fn with(fourth: &str) -> Vec<u8> {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Resources<</Font<</F1 4 0 R>>>>/Contents 4 0 R>>",
            fourth,
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut at = vec![];
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(b"xref\n0 5\n0000000000 65535 f \n");
        for a in at {
            out.extend(format!("{a:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF").bytes());
        out
    }

    #[test]
    fn an_object_the_first_reader_skips_comes_from_the_second() {
        let bad = with(
            "<</Type/Font/Subtype/Type1/BaseFont /Arial,Unicode MS /Encoding /WinAnsiEncoding>>",
        );
        let raw = Document::load_mem(&bad).unwrap();
        assert_eq!(lost(&raw), [(4, 0)], "sınama artık bir şey sınamıyor");
        let doc = super::super::doc::open(&bad).unwrap();
        assert!(lost(&doc).is_empty());
        let font = doc.get_dictionary((4, 0)).unwrap();
        assert_eq!(
            font.get(b"Encoding").unwrap().as_name().unwrap(),
            b"WinAnsiEncoding"
        );
        assert_eq!(
            font.get(b"BaseFont").unwrap().as_name().unwrap(),
            b"Arial,Unicode"
        );
    }

    /// Dosyayı tarayarak yeniden kurulan tablo, `endstream`i bozuk bir akıştan sonraki nesneyi atlar; asıl
    /// tablo onu biliyordur. Tabloda hiç yazılmamış sayfayı ise yalnızca tarama bulur.
    #[test]
    fn rebuilding_the_table_only_adds_what_is_missing() {
        let page = |contents: u32| {
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 90 90]/Contents {contents} 0 R>>")
        };
        let text = "<</Length 5>>\nstream\nq 1 Q\nendstream".to_string();
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R 5 0 R 12 0 R]/Count 3>>".to_string(),
            page(4),
            text.replace("endstream", "endstreXm"),
            page(6),
            text,
            page(6),
            "<</Type/Font/BaseFont /Arial,Unicode MS /Encoding /X>>".to_string(),
            "(silinmis metin)".to_string(),
            page(99),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut table = String::from("xref\n");
        // Son sayfa (12) tabloda yok; 9 silinmiş; 3'ün dosyada tabloya girmemiş ikinci bir hâli var.
        let numbers = [1, 2, 3, 4, 5, 6, 12, 8, 9, 3];
        for (at, (n, o)) in numbers.iter().zip(&objects).enumerate() {
            match n {
                9 => table += "9 1\n0000000000 00001 f \n",
                n if *n < 9 && at < 9 => table += &format!("{n} 1\n{:010} 00000 n \n", out.len()),
                _ => {}
            }
            out.extend(format!("{n} 0 obj\n{o}\nendobj\n").bytes());
        }
        let xref = out.len();
        out.extend(table.bytes());
        out.extend(format!("trailer\n<</Size 9/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF").bytes());

        let pages = |d: &Document| {
            let there = |p: &ObjectId| d.objects.contains_key(p);
            d.page_iter().filter(there).map(|p| p.0).collect::<Vec<_>>()
        };
        let raw = Document::load_mem(&out).unwrap();
        let scanned = LoadOptions {
            force_reconstruct: true,
            ..LoadOptions::default()
        };
        let scanned = Document::load_mem_with_options(&out, scanned).unwrap();
        assert_eq!(
            (pages(&raw), pages(&scanned)),
            (vec![3, 5], vec![3, 12]),
            "sınama artık bir şey sınamıyor"
        );
        let doc = super::super::doc::open(&out).unwrap();
        assert_eq!(pages(&doc), [3, 5, 12]);
        assert!(lost(&doc).is_empty());
        let first = doc.get_dictionary((3, 0)).unwrap();
        assert_eq!(first.get(b"Contents").unwrap(), &Object::Reference((4, 0)));
        assert!(!doc.objects.contains_key(&(9, 0)));
        // Yeni nesneler kurtarılanların üzerine yazılmaz.
        assert!(doc.max_id >= 12);
    }

    #[test]
    fn a_stream_nobody_can_open_is_reported_not_emptied() {
        let bad = with("<</Length 26>>\nstream BT /F1 9 Tf (metin) Tj ET\nendstream");
        let raw = Document::load_mem(&bad).unwrap();
        assert!(
            raw.get_dictionary((4, 0)).is_ok(),
            "sınama artık bir şey sınamıyor"
        );
        let doc = super::super::doc::open(&bad).unwrap();
        assert_eq!(lost(&doc), [(4, 0)]);
        // Akışı olmayan, uzunluğu yazılı sözlük yerinde kalır.
        let odd = with("<</Length 26/X 1>>");
        let doc = super::super::doc::open(&odd).unwrap();
        assert!(doc.get_dictionary((4, 0)).unwrap().has(b"X"));
    }

    #[test]
    fn a_stream_without_its_length_keeps_its_content() {
        let bad = with("<<>>\nstream\nBT /F1 9 Tf (metin) Tj ET\nendstream");
        let raw = Document::load_mem(&bad).unwrap();
        assert_eq!(half_read(&raw), [(4, 0)], "sınama artık bir şey sınamıyor");
        let doc = super::super::doc::open(&bad).unwrap();
        let s = doc.get_object((4, 0)).unwrap().as_stream().unwrap();
        assert_eq!(s.content.trim_ascii_end(), b"BT /F1 9 Tf (metin) Tj ET");
    }
}
