//! PDF belgesini okuma, denetleme, kayıpsız yeniden paketleme ve yazma (`lopdf`).
//!
//! Belge nesne nesne okunur ve aynı nesnelerle yeniden yazılır: sayfa ağacı, içerik akışları
//! (metin katmanı), yazı tipleri, yer imleri, bağlantılar, form alanları, bilgi sözlüğü ve XMP
//! meta verisi aynen kalır. Değişen yalnızca akışların sıkıştırılması (kayıpsız) ve küçültme
//! adımında seçilen resim nesneleridir.

use lopdf::{Document, LoadOptions, Object, ObjectId, SaveOptions, Stream};
use rayon::prelude::*;

use crate::{Control, ConvertError};

/// Tek bir akışın açılabileceği en büyük boyut (sıkıştırma bombasına karşı).
pub(super) const MAX_STREAM: usize = 512 * 1024 * 1024;

/// Belgeyi okur. Şifreli belge `Encrypted`, dijital imzalı belge `Signed` (yeniden yazmak
/// imzayı geçersiz kılar), okunamayan ya da sayfasız belge `Decode`.
pub(super) fn load(data: &[u8]) -> Result<Document, ConvertError> {
    let opts = LoadOptions {
        max_decompressed_size: Some(MAX_STREAM),
        ..LoadOptions::default()
    };
    let doc = match Document::load_mem_with_options(data, opts) {
        Ok(d) => d,
        Err(
            lopdf::Error::Decryption(_)
            | lopdf::Error::InvalidPassword
            | lopdf::Error::AlreadyEncrypted
            | lopdf::Error::UnsupportedSecurityHandler(_),
        ) => return Err(ConvertError::Encrypted),
        Err(_) => return Err(ConvertError::Decode),
    };
    // Parolasız açılabilen (yalnızca izinleri kısıtlanmış) belgeler de şifrelidir: şifresiz
    // yazmak izinleri kaldırır, şifreli yazmak burada desteklenmiyor.
    if doc.trailer.has(b"Encrypt") || doc.was_encrypted() {
        return Err(ConvertError::Encrypted);
    }
    let pages = doc.get_pages();
    // Sayfa ağacı sözlük olmayan (bozuk, eksik) sayfaya başvuruyorsa yazılacak belge de bozuk
    // olurdu: dokunulmaz.
    if pages.is_empty() || pages.values().any(|&id| !page_ok(&doc, id)) {
        return Err(ConvertError::Decode);
    }
    if signed(&doc) {
        return Err(ConvertError::Signed);
    }
    Ok(doc)
}

/// Sayfa sözlük mü ve içerik akışlarının hepsi okunabildi mi. Hasarlı belgede okuyucunun
/// kurtaramadığı içerik akışı yazılan belgede boş (`null`) kalırdı: sayfanın bir kısmı (metin
/// katmanı dahil) sessizce kaybolurdu. Bulanık testte görüldü; böyle belgeye dokunulmaz.
fn page_ok(doc: &Document, id: ObjectId) -> bool {
    let Ok(page) = doc.get_dictionary(id) else {
        return false;
    };
    let is_stream = |o: &Object| match o {
        Object::Reference(r) => matches!(doc.get_object(*r), Ok(Object::Stream(_))),
        _ => false,
    };
    match page.get(b"Contents") {
        Err(_) => true,
        Ok(Object::Reference(r)) => match doc.get_object(*r) {
            Ok(Object::Stream(_)) => true,
            Ok(Object::Array(a)) => a.iter().all(is_stream),
            _ => false,
        },
        Ok(Object::Array(a)) => a.iter().all(is_stream),
        Ok(_) => false,
    }
}

/// Belge dijital imzalı mı: imza değeri dolu bir imza alanı, `SigFlags`'te "imza var" biti ya
/// da `Perms` (DocMDP/UR3) sözlüğü.
fn signed(doc: &Document) -> bool {
    let Ok(cat) = doc.catalog() else {
        return false;
    };
    if cat.has(b"Perms") {
        return true;
    }
    let form = cat.get(b"AcroForm").ok().and_then(|f| match f {
        Object::Reference(id) => doc.get_dictionary(*id).ok(),
        Object::Dictionary(d) => Some(d),
        _ => None,
    });
    if let Some(form) = form {
        let flags = form.get(b"SigFlags").and_then(Object::as_i64).unwrap_or(0);
        if flags & 1 == 1 {
            return true;
        }
    }
    doc.objects.values().any(|o| {
        let d = match o {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &s.dict,
            _ => return false,
        };
        d.get(b"FT").and_then(Object::as_name).ok() == Some(b"Sig")
            && d.get(b"V").is_ok_and(|v| !v.is_null())
    })
}

/// PDF/A-1 nesne akışlarını ve çapraz başvuru akışlarını yasaklar (PDF 1.4 tabanlı). Belge
/// XMP'sinde `pdfaid:part` 1 ise bunlar kullanılmaz.
pub(super) fn is_pdfa1(doc: &Document) -> bool {
    let Some(meta) = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Metadata").ok())
        .and_then(|m| m.as_reference().ok())
        .and_then(|id| doc.get_object(id).ok())
        .and_then(|o| o.as_stream().ok())
    else {
        return false;
    };
    let Ok(xmp) = meta.get_plain_content_with_limit(16 * 1024 * 1024) else {
        return false;
    };
    let text = String::from_utf8_lossy(&xmp);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("pdfaid:part=\"1\"")
        || compact.contains("pdfaid:part='1'")
        || compact.contains("<pdfaid:part>1</pdfaid:part>")
}

/// Belgeyi yazar. `modern`: nesne akışları ve çapraz başvuru akışı (PDF 1.5) kullanılır; küçük
/// nesneler (sayfa sözlükleri, yazı tipi tanımları, yer imleri) birlikte sıkıştırılır.
pub(super) fn save(doc: &mut Document, modern: bool) -> Result<Vec<u8>, ConvertError> {
    let mut out = Vec::new();
    let r = if modern {
        let opts = SaveOptions::builder()
            .use_object_streams(true)
            .use_xref_streams(true)
            .compression_level(9)
            .build();
        doc.save_with_options(&mut out, opts)
    } else {
        doc.save_to(&mut out)
    };
    r.map_err(|_| ConvertError::Encode)?;
    Ok(out)
}

/// Yazılan belgenin bağımsız bir okuyucuyla (hayro) açılabildiğini ve sayfa sayısının aynı
/// kaldığını denetler. Tutmazsa sonuç yazılmaz (`Encode`).
pub(super) fn verify(bytes: &[u8], pages: usize) -> Result<(), ConvertError> {
    let pdf = hayro::hayro_syntax::Pdf::new(bytes.to_vec()).map_err(|_| ConvertError::Encode)?;
    if pdf.pages().len() != pages {
        return Err(ConvertError::Encode);
    }
    Ok(())
}

/// Kayıpsız adım: sıkıştırılmamış akışlar Flate ile sıkıştırılır, Flate akışları libdeflate'in
/// daha güçlü düzeyleriyle yeniden sıkıştırılır (yalnızca küçülürse; açılan baytlar aynı kalır,
/// öngörücü ayarları korunur). Başvurulmayan nesneler atılır.
pub(super) fn lossless(
    doc: &mut Document,
    ctl: &Control<'_>,
    progress: &(dyn Fn(f32) + Sync),
) -> Result<(), ConvertError> {
    doc.prune_objects();
    let ids: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(&id, o)| match o {
            Object::Stream(s) if repackable(s) => Some(id),
            _ => None,
        })
        .collect();
    let total = ids.len().max(1);
    let done = std::sync::atomic::AtomicUsize::new(0);
    // Açılmış veri en çok bu kadar bellekte birlikte tutulur.
    const BUDGET: usize = 384 * 1024 * 1024;
    let mut results = Vec::new();
    for chunk in chunks(&ids, |id| cost(doc, *id), BUDGET) {
        ctl.check()?;
        let objects = &doc.objects;
        let part: Vec<(ObjectId, Repacked)> = chunk
            .par_iter()
            .filter_map(|id| {
                if ctl.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return None;
                }
                let s = objects.get(id)?.as_stream().ok()?;
                let r = repack(s);
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                progress(n as f32 / total as f32);
                r.map(|r| (*id, r))
            })
            .collect();
        results.extend(part);
    }
    ctl.check()?;
    for (id, r) in results {
        if let Ok(Object::Stream(s)) = doc.get_object_mut(id) {
            if r.flate {
                s.dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
            }
            s.set_content(r.content);
        }
    }
    Ok(())
}

struct Repacked {
    content: Vec<u8>,
    /// Akışa `FlateDecode` süzgeci eklenecek (önceden süzgeçsizdi).
    flate: bool,
}

/// Yeniden paketlenebilecek akış: süzgeçsiz ya da yalnızca Flate'li. Meta veri akışı
/// (PDF/A gereği sıkıştırılmaz), dış dosyaya başvuran akışlar ve yazarken yeniden üretilen
/// nesne/çapraz başvuru akışları dışarıda kalır.
fn repackable(s: &Stream) -> bool {
    let ty = s.dict.get(b"Type").and_then(Object::as_name).ok();
    if matches!(ty, Some(b"Metadata" | b"XRef" | b"ObjStm")) || s.dict.has(b"F") {
        return false;
    }
    match s.dict.get(b"Filter") {
        Err(_) => s.content.len() >= 64,
        Ok(f) => only_flate(f),
    }
}

fn only_flate(f: &Object) -> bool {
    match f {
        Object::Name(n) => n == b"FlateDecode" || n == b"Fl",
        Object::Array(a) => {
            a.len() == 1 && matches!(&a[0], Object::Name(n) if n == b"FlateDecode" || n == b"Fl")
        }
        _ => false,
    }
}

/// Akışın açılmış hâlinin tahmini bellek maliyeti.
fn cost(doc: &Document, id: ObjectId) -> usize {
    let Ok(s) = doc.get_object(id).and_then(Object::as_stream) else {
        return 0;
    };
    let n = |k: &[u8]| s.dict.get(k).and_then(Object::as_i64).unwrap_or(0).max(0) as usize;
    let image = n(b"Width")
        .saturating_mul(n(b"Height"))
        .saturating_mul(3)
        .saturating_mul(n(b"BitsPerComponent").max(8) / 8);
    image.max(s.content.len().saturating_mul(4)).min(MAX_STREAM)
}

fn repack(s: &Stream) -> Option<Repacked> {
    if s.dict.get(b"Filter").is_err() {
        let packed = deflate(&s.content)?;
        // Süzgeç adı da yer tutar; belirgin kazanç yoksa dokunulmaz.
        return (packed.len() + 24 < s.content.len()).then_some(Repacked {
            content: packed,
            flate: true,
        });
    }
    let raw =
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&s.content, MAX_STREAM).ok()?;
    let packed = deflate(&raw)?;
    (packed.len() < s.content.len()).then_some(Repacked {
        content: packed,
        flate: false,
    })
}

/// zlib biçiminde sıkıştırır. libdeflate'in en güçlü düzeyi (12) küçük akışlarda; büyük
/// akışlarda süre için 9 ve 6 (12, MB başına ~0,1–0,3 sn sürer).
pub(super) fn deflate(data: &[u8]) -> Option<Vec<u8>> {
    let level = match data.len() {
        0..=4_000_000 => 12,
        4_000_001..=32_000_000 => 9,
        _ => 6,
    };
    let lvl = libdeflater::CompressionLvl::new(level).ok()?;
    let mut c = libdeflater::Compressor::new(lvl);
    let mut out = vec![0u8; c.zlib_compress_bound(data.len())];
    let n = c.zlib_compress(data, &mut out).ok()?;
    out.truncate(n);
    Some(out)
}

/// Öğeleri, her parçanın toplam maliyeti `budget`'ı aşmayacak biçimde ardışık parçalara böler
/// (tek başına büyük öğe kendi parçasında kalır). Parçalar sırayla, parçanın içi paralel işlenir:
/// bellek sınırlı kalır.
pub(super) fn chunks<T: Copy>(
    items: &[T],
    cost: impl Fn(&T) -> usize,
    budget: usize,
) -> Vec<Vec<T>> {
    let mut out: Vec<Vec<T>> = Vec::new();
    let mut cur: Vec<T> = Vec::new();
    let mut sum = 0usize;
    for it in items {
        let c = cost(it);
        if !cur.is_empty() && sum.saturating_add(c) > budget {
            out.push(std::mem::take(&mut cur));
            sum = 0;
        }
        sum = sum.saturating_add(c);
        cur.push(*it);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_respect_the_budget() {
        let c = chunks(&[5, 5, 5, 20, 1], |&x| x, 10);
        assert_eq!(c, vec![vec![5, 5], vec![5], vec![20], vec![1]]);
        assert!(chunks::<u8>(&[], |_| 1, 10).is_empty());
    }

    #[test]
    fn deflate_round_trips() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let z = deflate(&data).unwrap();
        assert!(z.len() < data.len() / 10);
        assert_eq!(
            miniz_oxide::inflate::decompress_to_vec_zlib(&z).unwrap(),
            data
        );
    }
}
