//! Sayfanın gerçekten kullandığı kaynaklar (yazı tipi, resim, desen …).
//!
//! Birçok üretici bütün belgenin kaynaklarını tek sözlükte toplar ve her sayfadan ona başvurur:
//! 500 sayfalık taramanın 1 sayfası, 500 sayfanın resimlerini de taşırdı. Belgenin yalnızca bir kısmı
//! alınıyorsa her sayfaya, içeriğinde adı geçen kaynaklar yazılır.
//!
//! Yanlışlıkla eksiltmemek için adlar işleçlere göre değil, içerikte geçen her `/Ad` olarak
//! toplanır (dizgi ya da satır içi resim verisindeki rastlantılar yalnızca fazladan kaynak bırakır).
//! İçeriği eksiksiz açılamayan sayfada hiçbir şey ayıklanmaz.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::source::{deref, get, get_dict, get_name};
use crate::compress::pdf::doc::MAX_STREAM;

/// Adıyla çağrılan kaynak türleri. Ötekiler (`ProcSet`) olduğu gibi kalır.
pub(super) const KINDS: [&[u8]; 7] = [
    b"Font",
    b"XObject",
    b"ExtGState",
    b"ColorSpace",
    b"Pattern",
    b"Shading",
    b"Properties",
];

/// Bir akışın üst üste en çok süzgeci.
const MAX_FILTERS: usize = 8;

pub(super) type Names = HashSet<Vec<u8>>;

/// Akışlarda geçen adlar; her akış bir kez açılır.
#[derive(Default)]
pub(super) struct NameCache(RefCell<HashMap<ObjectId, Option<Rc<Names>>>>);

impl NameCache {
    /// Akış açılamıyorsa `None`.
    pub fn of(&self, doc: &Document, id: ObjectId) -> Option<Rc<Names>> {
        if let Some(n) = self.0.borrow().get(&id) {
            return n.clone();
        }
        let n = doc
            .get_object(id)
            .ok()
            .and_then(|o| o.as_stream().ok())
            .and_then(|s| plain(doc, s))
            .map(|c| {
                let mut n = Names::new();
                scan(&c, &mut n);
                Rc::new(n)
            });
        self.0.borrow_mut().insert(id, n.clone());
        n
    }
}

/// Akışın açılmış hâli. Hasarlı (yarıda kesilen) Flate verisi açılmamış sayılır.
pub(super) fn plain(doc: &Document, s: &Stream) -> Option<Vec<u8>> {
    let Some(filter) = get(doc, &s.dict, b"Filter") else {
        return Some(s.content.clone());
    };
    let names: Vec<&[u8]> = match filter {
        Object::Name(n) => vec![n],
        Object::Array(a) => a
            .iter()
            .map(|o| deref(doc, o).as_name().ok())
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let parms = get(doc, &s.dict, b"DecodeParms").or_else(|| get(doc, &s.dict, b"DP"));
    let flate = matches!(names.as_slice(), [n] if *n == b"FlateDecode" || *n == b"Fl");
    if flate && parms.is_none() {
        return miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&s.content, MAX_STREAM)
            .ok();
    }
    if names.len() > MAX_FILTERS {
        return None;
    }
    // Süzgeç ve ayarları başka nesnelerde olabilir; lopdf onları yalnızca doğrudan yazılıysa okur.
    let setting = |at: usize| match parms? {
        Object::Array(a) => deref(doc, a.get(at)?).as_dict().ok(),
        o => o.as_dict().ok(),
    };
    let mut out = s.content.clone();
    for (at, name) in names.into_iter().enumerate() {
        // lopdf yarıda kesilen Flate verisinin açılabilen kısmını hatasız döner: önce bütün mü bakılır.
        if matches!(name, b"FlateDecode" | b"Fl") {
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&out, MAX_STREAM).ok()?;
        }
        let mut d = Dictionary::new();
        d.set("Filter", Object::Name(name.to_vec()));
        if let Some(p) = setting(at) {
            let direct = p.iter().map(|(k, v)| (k.clone(), deref(doc, v).clone()));
            d.set("DecodeParms", direct.collect::<Dictionary>());
        }
        out = Stream::new(d, out)
            .decompressed_content_with_limit(MAX_STREAM)
            .ok()?;
    }
    Some(out)
}

/// İçerikte geçen bütün adları ekler.
pub(super) fn scan(content: &[u8], out: &mut Names) {
    let end = |c: &u8| {
        matches!(c, 0 | 9 | 10 | 12 | 13 | 32)
            || matches!(
                c,
                b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
            )
    };
    let mut i = 0;
    while let Some(p) = content[i..].iter().position(|&c| c == b'/') {
        let start = i + p + 1;
        let len = content[start..]
            .iter()
            .position(end)
            .unwrap_or(content.len() - start);
        let raw = &content[start..start + len];
        if !raw.is_empty() {
            if raw.contains(&b'#') {
                out.insert(unescape(raw));
            }
            if !out.contains(raw) {
                out.insert(raw.to_vec());
            }
        }
        i = start + len;
    }
}

/// Addaki `#xx` kaçışları.
fn unescape(raw: &[u8]) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let pair = (raw[i] == b'#')
            .then(|| Some(hex(*raw.get(i + 1)?)? << 4 | hex(*raw.get(i + 2)?)?))
            .flatten();
        match pair {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(raw[i]);
                i += 1;
            }
        }
    }
    out
}

/// `names`'e, kullanılan kaynakların içindeki akışların kendi sözlüklerinde bulunmayan adlarını da
/// ekler: kendi `Resources`'ı olmayan (ya da eksik olan) form, desen ve Type 3 yazı tipi, adlarını
/// çağıran sayfanın kaynaklarında arar. İçlerinden biri açılamıyorsa `false`.
pub(super) fn close(
    doc: &Document,
    cache: &NameCache,
    resources: &Dictionary,
    names: &mut Names,
) -> bool {
    let mut seen = HashSet::new();
    let mut todo: Vec<Vec<u8>> = names.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        for kind in KINDS {
            let Some(o) = get_dict(doc, resources, kind).and_then(|d| d.get(&name).ok()) else {
                continue;
            };
            for (id, own) in inner(doc, kind, o) {
                if !seen.insert(id) {
                    continue;
                }
                let Some(used) = cache.of(doc, id) else {
                    return false;
                };
                for n in used.iter() {
                    if !own.is_some_and(|r| defines(doc, r, n)) && names.insert(n.clone()) {
                        todo.push(n.clone());
                    }
                }
            }
        }
    }
    true
}

fn defines(doc: &Document, resources: &Dictionary, name: &[u8]) -> bool {
    KINDS
        .iter()
        .any(|k| get_dict(doc, resources, k).is_some_and(|d| d.has(name)))
}

/// Bir kaynağın içindeki içerik akışları ve onların kendi kaynak sözlüğü.
fn inner<'a>(
    doc: &'a Document,
    kind: &[u8],
    o: &'a Object,
) -> Vec<(ObjectId, Option<&'a Dictionary>)> {
    let stream = |o: &'a Object| -> Option<(ObjectId, &'a Stream)> {
        let (id, s) = doc.dereference(o).ok()?;
        Some((id?, s.as_stream().ok()?))
    };
    match kind {
        b"XObject" | b"Pattern" => match stream(o) {
            Some((id, s)) if is_content(doc, &s.dict) => {
                vec![(id, get_dict(doc, &s.dict, b"Resources"))]
            }
            _ => vec![],
        },
        b"Font" => {
            let Ok(font) = deref(doc, o).as_dict() else {
                return vec![];
            };
            glyphs(doc, font)
                .into_iter()
                .map(|id| (id, get_dict(doc, font, b"Resources")))
                .collect()
        }
        b"ExtGState" => deref(doc, o)
            .as_dict()
            .ok()
            .and_then(|g| get_dict(doc, g, b"SMask"))
            .and_then(|m| stream(m.get(b"G").ok()?))
            .map(|(id, s)| (id, get_dict(doc, &s.dict, b"Resources")))
            .into_iter()
            .collect(),
        _ => vec![],
    }
}

/// İçerik akışı taşıyan akış mı: form nesnesi ya da döşeme deseni (resim değil).
pub(super) fn is_content(doc: &Document, d: &Dictionary) -> bool {
    get_name(doc, d, b"Subtype") == Some(b"Form")
        || matches!(get(doc, d, b"PatternType"), Some(Object::Integer(1)))
}

/// Type 3 yazı tipinin harf akışları; başka yazı tipinde boş.
pub(super) fn glyphs(doc: &Document, font: &Dictionary) -> Vec<ObjectId> {
    if get_name(doc, font, b"Subtype") != Some(b"Type3") {
        return vec![];
    }
    get_dict(doc, font, b"CharProcs")
        .into_iter()
        .flat_map(|d| d.iter())
        .filter_map(|(_, o)| o.as_reference().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(c: &[u8]) -> Vec<String> {
        let mut n = Names::new();
        scan(c, &mut n);
        let mut v: Vec<String> = n
            .iter()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn every_name_in_the_content_is_found() {
        let c = b"/F1 12 Tf(a/b)Tj/Im0 Do[/P1]/A#20B gs\n/OC/MC0 BDC /Son";
        assert_eq!(
            names(c),
            ["A B", "A#20B", "F1", "Im0", "MC0", "OC", "P1", "Son", "b"]
        );
        assert!(names(b"q 1 0 0 1 0 0 cm Q").is_empty());
        // Bozuk kaçış olduğu gibi kalır, sondaki tek bölü ad değildir.
        assert_eq!(names(b"/a#zz /"), ["a#zz"]);
    }

    #[test]
    fn a_truncated_stream_is_not_trusted() {
        let doc = Document::new();
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&b"/F1 12 Tf ".repeat(400), 6);
        let mut d = Dictionary::new();
        d.set("Filter", "FlateDecode");
        let ok = Stream::new(d.clone(), z.clone());
        assert_eq!(plain(&doc, &ok).unwrap().len(), 4000);
        let cut = Stream::new(d, z[..z.len() / 2].to_vec());
        assert!(plain(&doc, &cut).is_none());
    }

    #[test]
    fn filters_and_their_settings_may_live_in_other_objects() {
        let mut doc = Document::new();
        let hex = b"2f4631203132205466>".to_vec();
        let f = doc.add_object(Object::Array(vec![Object::Name(
            b"ASCIIHexDecode".to_vec(),
        )]));
        let mut d = Dictionary::new();
        d.set("Filter", f);
        assert_eq!(plain(&doc, &Stream::new(d, hex)).unwrap(), b"/F1 12 Tf");
    }
}
