//! Kaynak PDF: açma, sayfa ağacını gezme ve sayfaya üst düğümlerden geçen özellikler.
//!
//! Sayfa ağacı `lopdf`'in sayfa listesiyle değil burada gezilir: türü yazılmamış ara düğümler, sözlüğü
//! doğrudan listede duran sayfalar ve döngüler de doğru karşılanır; her sayfada `Resources`,
//! `MediaBox`, `CropBox` ve `Rotate`'in hangi düğümden geldiği tek geçişte bulunur.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use lopdf::xref::XrefEntry;
use lopdf::{Dictionary, Document, Object, ObjectId};
use pf_core::{detect, Format};
use sha2::{Digest, Sha256};

use super::build::conformance;
use super::form::Form;
use super::link::{places, Dests, Places};
use super::outline::Outline;
use super::resources::NameCache;
use super::tags::Tags;
use crate::compress::pdf::doc as base;
use crate::ConvertError;

/// Sayfa ağacında bakılacak en çok düğüm ve inilecek en büyük derinlik.
const MAX_NODES: usize = 500_000;
const MAX_DEPTH: usize = 256;

/// Bir sayfa. `*_at`: özelliğin yazılı olduğu nesne (sayfanın kendisi ya da bir üst düğüm).
#[derive(Clone)]
pub(super) struct Leaf {
    /// Sözlüğü doğrudan `Kids` listesinde duran (kurala aykırı) sayfada `None`.
    pub id: Option<ObjectId>,
    inline: Option<Dictionary>,
    pub resources_at: Option<ObjectId>,
    pub media_at: Option<ObjectId>,
    pub crop_at: Option<ObjectId>,
    /// 0, 90, 180 ya da 270.
    pub rotate: i64,
}

impl Leaf {
    pub fn dict<'a>(&'a self, doc: &'a Document) -> Option<&'a Dictionary> {
        match (&self.inline, self.id) {
            (Some(d), _) => Some(d),
            (None, Some(id)) => doc.get_dictionary(id).ok(),
            _ => None,
        }
    }

    /// Sayfanın kendisinde ya da üst düğümünde yazılı özellik.
    pub fn inherited<'a>(
        &'a self,
        doc: &'a Document,
        at: Option<ObjectId>,
        key: &[u8],
    ) -> Option<&'a Object> {
        match at {
            Some(id) => doc.get_dictionary(id).ok()?.get(key).ok(),
            None => self.inline.as_ref()?.get(key).ok(),
        }
    }
}

/// Açılmış kaynak belge ve sayfaları.
pub(super) struct Source {
    pub doc: Document,
    pub pages: Vec<Leaf>,
    /// Sayfa nesnesi → sayfanın sırası.
    pub order: HashMap<ObjectId, usize>,
    pub dests: Dests,
    pub places: Places,
    pub form: Form,
    pub outline: Outline,
    pub tags: Tags,
    pub names: NameCache,
    /// Bir ölçünlüğe (PDF/A gibi) uyduğunu söylüyor.
    pub claims: bool,
    pub signed: bool,
    pub stamp: String,
}

impl Source {
    pub fn open(path: &Path) -> Result<Self, ConvertError> {
        let data = read(path)?;
        let stamp = stamp(&data);
        let doc = base::open(&data)?;
        drop(data);
        let pages = leaves(&doc)?;
        let mut order = HashMap::with_capacity(pages.len());
        for (i, p) in pages.iter().enumerate() {
            if let Some(id) = p.id {
                // Aynı sayfa nesnesi ağaçta iki kez geçiyorsa bağlantılar ilkine gider.
                order.entry(id).or_insert(i);
            }
        }
        let dests = Dests::read(&doc);
        let form = Form::read(&doc);
        let outline = Outline::read(&doc);
        let tags = Tags::read(&doc, &order);
        let mut src = Source {
            claims: conformance(&doc),
            signed: form.any_signed(&doc),
            stamp,
            doc,
            pages,
            order,
            dests,
            places: Places::new(),
            form,
            outline,
            tags,
            names: NameCache::default(),
        };
        src.places = places(&src);
        Ok(src)
    }
}

/// Dosyanın baytları; içerik PDF değilse `Unsupported`.
pub(super) fn read(path: &Path) -> Result<Vec<u8>, ConvertError> {
    if detect(path)?.format != Format::Pdf {
        return Err(ConvertError::Unsupported);
    }
    std::fs::read(path).map_err(|e| ConvertError::from_read(&e))
}

/// Dosyanın içeriğinin özeti (`Info::stamp`). Değişiklik zamanına bakılmaz: eşitleme programları
/// değişmeyen dosyanınkini de yeniler.
pub(super) fn stamp(data: &[u8]) -> String {
    let hash = Sha256::digest(data);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// Dinamik XFA formu: asıl form, yalnızca Adobe Reader'ın çizdiği veridedir; belgede "lütfen bekleyin"
/// yazan bir kapak sayfası durur. Ondan yapılan dosyada form kalmazdı.
fn only_a_cover(doc: &Document) -> bool {
    let Ok(cat) = doc.catalog() else { return false };
    matches!(
        get(doc, cat, b"NeedsRendering"),
        Some(Object::Boolean(true))
    ) && get_dict(doc, cat, b"AcroForm").is_some_and(|f| get(doc, f, b"XFA").is_some())
}

/// Belgenin sayfaları, sırasıyla. Sayfası olmayan belge `Decode`, sayfası kapaktan ibaret form
/// `AdobeForm`.
pub(super) fn leaves(doc: &Document) -> Result<Vec<Leaf>, ConvertError> {
    #[derive(Clone, Copy, Default)]
    struct Above {
        resources: Option<ObjectId>,
        media: Option<ObjectId>,
        crop: Option<ObjectId>,
        rotate: i64,
    }
    fn below(doc: &Document, id: ObjectId, d: &Dictionary, up: Above) -> Above {
        let own = |k: &[u8], prev| if d.has(k) { Some(id) } else { prev };
        Above {
            resources: own(b"Resources", up.resources),
            media: own(b"MediaBox", up.media),
            crop: own(b"CropBox", up.crop),
            rotate: rotation(doc, d).unwrap_or(up.rotate),
        }
    }

    if only_a_cover(doc) {
        return Err(ConvertError::AdobeForm);
    }
    let root = doc
        .catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(|_| ConvertError::Decode)?;
    let top = doc.get_dictionary(root).map_err(|_| ConvertError::Decode)?;
    let mut out = Vec::new();
    let mut seen = 0usize;
    // Kökten geçerli düğüme yol: döngü burada yakalanır (aynı sayfanın yinelenmesi döngü değildir).
    let mut path = vec![root];
    // Kurala aykırı ama okuyucuların açtığı belge: `Pages` doğrudan tek sayfayı gösteriyor.
    let alone = [Object::Reference(root)];
    let list = if top.has_type(b"Page") {
        path.clear();
        &alone[..]
    } else {
        kids(doc, top)
    };
    let mut stack = vec![(list, 0usize, below(doc, root, top, Above::default()))];
    while let Some((list, at, up)) = stack.last_mut() {
        let Some(kid) = list.get(*at) else {
            stack.pop();
            path.pop();
            continue;
        };
        *at += 1;
        seen += 1;
        if seen > MAX_NODES {
            return Err(ConvertError::Decode);
        }
        let up = *up;
        let (id, d) = match kid {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(Object::Dictionary(d)) => (Some(*id), d),
                // Tanımsız nesne "yok" demektir; tanımlı olup okunamayan sayfa sessizce atlanmaz.
                _ if unreadable(doc, *id) => return Err(ConvertError::Decode),
                _ => continue,
            },
            Object::Dictionary(d) => (None, d),
            _ => continue,
        };
        let ty = d.get(b"Type").and_then(Object::as_name).ok();
        let node = ty == Some(b"Pages") || (ty != Some(b"Page") && !kids(doc, d).is_empty());
        if node {
            let Some(id) = id else { continue };
            if path.contains(&id) || stack.len() >= MAX_DEPTH {
                continue;
            }
            path.push(id);
            stack.push((kids(doc, d), 0, below(doc, id, d, up)));
            continue;
        }
        let own = |k: &[u8], prev| if d.has(k) { id } else { prev };
        out.push(Leaf {
            id,
            resources_at: own(b"Resources", up.resources),
            media_at: own(b"MediaBox", up.media),
            crop_at: own(b"CropBox", up.crop),
            rotate: rotation(doc, d).unwrap_or(up.rotate),
            inline: id.is_none().then(|| d.clone()),
        });
    }
    if out.is_empty() {
        return Err(ConvertError::Decode);
    }
    Ok(out)
}

fn kids<'a>(doc: &'a Document, d: &'a Dictionary) -> &'a [Object] {
    match get(doc, d, b"Kids") {
        Some(Object::Array(a)) => a,
        _ => &[],
    }
}

/// Sözlükteki `Rotate`; 90'ın katı değilse okuyucular gibi 0 sayılır.
fn rotation(doc: &Document, d: &Dictionary) -> Option<i64> {
    let r = match get(doc, d, b"Rotate")? {
        Object::Integer(n) => *n,
        Object::Real(f) if f.is_finite() => *f as i64,
        _ => return None,
    };
    let r = r.rem_euclid(360);
    Some(if r % 90 == 0 { r } else { 0 })
}

/// Çapraz başvuru tablosunda yeri yazılı olduğu hâlde okunamamış nesne mi (belge hasarlı).
pub(super) fn unreadable(doc: &Document, id: ObjectId) -> bool {
    !doc.objects.contains_key(&id)
        && match doc.reference_table.get(id.0) {
            Some(XrefEntry::Normal { generation, .. }) => *generation == id.1,
            Some(XrefEntry::Compressed { .. }) => id.1 == 0,
            _ => false,
        }
}

/// Başvuruyu izler; bulunamayan nesne `Null`.
pub(super) fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    doc.dereference(o).map_or(&Object::Null, |(_, o)| o)
}

/// Sözlükteki değer, başvurusu izlenmiş; yoksa ya da `null` ise `None`.
pub(super) fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    match deref(doc, d.get(key).ok()?) {
        Object::Null => None,
        o => Some(o),
    }
}

/// Yalın değer (sayı, ad, dizgi) ya da onların dizisi, başvuruları izlenmiş. Kaynaktaki nesne
/// numarası çıktıda başka bir nesneyi gösterir: `Copier`'dan geçmeyen her değer buradan geçer.
pub(super) fn literal(doc: &Document, o: &Object) -> Option<Object> {
    let one = |o: &Object| match deref(doc, o) {
        Object::Null
        | Object::Reference(_)
        | Object::Array(_)
        | Object::Dictionary(_)
        | Object::Stream(_) => None,
        o => Some(o.clone()),
    };
    match deref(doc, o) {
        Object::Array(a) => a.iter().map(one).collect::<Option<_>>().map(Object::Array),
        o => one(o),
    }
}

pub(super) fn get_dict<'a>(
    doc: &'a Document,
    d: &'a Dictionary,
    key: &[u8],
) -> Option<&'a Dictionary> {
    get(doc, d, key)?.as_dict().ok()
}

pub(super) fn get_name<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    get(doc, d, key)?.as_name().ok()
}

/// Ad ya da sayı ağacının (`Names`, `Nums`) yaprakları, sırasıyla. Derinlik, düğüm sayısı ve
/// döngüler sınırlıdır.
pub(super) fn tree_pairs<'a>(
    doc: &'a Document,
    root: &'a Dictionary,
    leaf: &[u8],
) -> Vec<(&'a Object, &'a Object)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if let Some(Object::Array(pairs)) = get(doc, node, leaf) {
            for [k, v] in pairs.as_chunks().0 {
                out.push((deref(doc, k), v));
                if out.len() >= MAX_NODES {
                    return out;
                }
            }
        }
        if let Some(Object::Array(kids)) = get(doc, node, b"Kids") {
            for k in kids.iter().rev() {
                let Ok(id) = k.as_reference() else { continue };
                if seen.len() < MAX_NODES && seen.insert(id) {
                    if let Ok(d) = doc.get_dictionary(id) {
                        stack.push(d);
                    }
                }
            }
        }
    }
    out
}
