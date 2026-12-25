//! Nesnelerin dosyadaki yerlerini gösteren tablo (çapraz başvuru akışı). `lopdf` onu sıkıştırmadan
//! yazar: nesne başına 7 bayt. Küçük nesnesi çok olan (etiketli) belgede yarım megabaytı buluyor, sayfası
//! hiç değişmeyen dosya %12 büyüyordu.

use crate::compress::pdf::doc::deflate;

/// Satır: tür (1), yer (4), sıra (2).
const ROW: usize = 7;

/// Tabloyu sıkıştırır: her satırın öncekinden farkı yazılır (PNG "Up"), ardışık satırlar neredeyse yer
/// tutmaz. Değişen yerin başını döner; düzen beklenenden farklıysa ya da kazanç yoksa dosya aynı kalır.
pub(super) fn pack(file: &mut Vec<u8>) -> Option<usize> {
    let end = rfind(file, b"\nstartxref\n")?;
    let start = number(&file[end + 11..])?;
    let body = start + find(file.get(start..end)?, b">>stream\n")? + 9;
    let head = &file[start..body];
    let length = rfind(head, b"/Length ")?;
    let n = number(&head[length + 8..])?;
    let rows = file.get(body..body.checked_add(n)?)?;
    let known = find(head, b"/W[1 4 2]").is_some() && find(head, b"/Filter").is_none();
    if !known || n % ROW != 0 || !file[body + n..].starts_with(b"\nendstream") {
        return None;
    }
    let mut above = [0u8; ROW];
    let mut up = Vec::with_capacity(n / ROW * (ROW + 1));
    for row in rows.as_chunks::<ROW>().0 {
        up.push(2);
        up.extend(row.iter().zip(above).map(|(a, b)| a.wrapping_sub(b)));
        above = *row;
    }
    let packed = deflate(&up)?;
    let keys = "/Filter/FlateDecode/DecodeParms<</Predictor 12/Columns 7>>/Length";
    let mut tail = head[..length].to_vec();
    tail.extend(format!("{keys} {}>>stream\n", packed.len()).bytes());
    tail.extend(packed);
    tail.extend(format!("\nendstream\nendobj\nstartxref\n{start}\n%%EOF\n").bytes());
    if tail.len() >= file.len() - start {
        return None;
    }
    file.truncate(start);
    file.extend(tail);
    Some(start)
}

fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|w| w == what)
}

fn rfind(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).rposition(|w| w == what)
}

/// Baştaki sayı.
fn number(text: &[u8]) -> Option<usize> {
    let digits = text.iter().take_while(|c| c.is_ascii_digit()).count();
    std::str::from_utf8(&text[..digits]).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::xref::XrefType;
    use lopdf::{dictionary, Document, Object, SaveOptions};

    fn saved(objects: i64, table: bool) -> Vec<u8> {
        let mut doc = Document::new();
        let pages = doc.new_object_id();
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), 9.into(), 9.into()],
        });
        let node = dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] };
        doc.objects.insert(pages, node.into());
        let many: Vec<Object> = (0..objects).map(|i| doc.add_object(i).into()).collect();
        let root = dictionary! { "Type" => "Catalog", "Pages" => pages, "Cok" => many };
        let root = doc.add_object(root);
        doc.trailer.set("Root", root);
        doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
        let mut out = vec![];
        let options = SaveOptions::builder()
            .use_object_streams(table)
            .use_xref_streams(table);
        doc.save_with_options(&mut out, options.build()).unwrap();
        out
    }

    #[test]
    fn a_packed_table_finds_the_same_objects() {
        let plain = saved(5_000, true);
        let mut file = plain.clone();
        let at = pack(&mut file).unwrap();
        assert_eq!(file[..at], plain[..at]);
        // 35 KB'lık tablodan birkaç yüz bayt kalır.
        assert!(
            plain.len() - file.len() > 34_000,
            "{} {}",
            plain.len(),
            file.len()
        );
        let objects = |file: &[u8]| {
            let mut all = Document::load_mem(file).unwrap().objects;
            all.retain(|_, o| !matches!(o, Object::Stream(_)));
            all
        };
        assert_eq!(objects(&file).len(), 5_003);
        assert!(objects(&file) == objects(&plain));
        let pdf = hayro::hayro_syntax::Pdf::new(file.clone()).unwrap();
        assert_eq!(pdf.pages().len(), 1);
        // İkinci kez sıkıştırılacak bir şey kalmaz.
        let once = file.clone();
        assert_eq!((pack(&mut file), file), (None, once));
    }

    #[test]
    fn an_unknown_layout_is_left_alone() {
        let table = saved(100, false);
        for odd in [
            table,
            vec![],
            b"%PDF-1.7\nstartxref\n99999999999\n%%EOF".to_vec(),
        ] {
            let mut file = odd.clone();
            assert_eq!((pack(&mut file), file), (None, odd));
        }
        // Kesilen dosyada panik olmaz.
        let whole = saved(100, true);
        for cut in 0..whole.len() {
            let _ = pack(&mut whole[..cut].to_vec());
        }
    }
}
