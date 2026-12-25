//! Etiket ağacı: ekran okuyucuların kullandığı başlık, paragraf, tablo yapısı. Alınan sayfalarda
//! içeriği kalan öğeler, üstleriyle birlikte taşınır.
//!
//! İçerikten öğeye dönen tablo (`ParentTree`) kaynaktan kopyalanmaz, ağacın kendisinden yeniden
//! kurulur. Belge ancak alınan bütün sayfalar etiketli belgelerden geliyorsa "etiketli" işaretlenir.

use std::collections::{BTreeMap, HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

use super::build::Part;
use super::source::{deref, get, get_dict, get_name, literal, unreadable, Source};
use super::Note;

const MAX_ELEMS: usize = 2_000_000;
const MAX_DEPTH: usize = 128;
/// Bir sayfadaki işaretli içeriğin en büyük sıra numarası (dizi bu boyda yazılır).
const MAX_MARK: u32 = 200_000;

enum Kid {
    Elem(usize),
    /// İşaretli içerik: sayfanın ya da `stream`in içindeki `id` numaralı parça.
    Mark {
        page: usize,
        id: u32,
        stream: Option<ObjectId>,
    },
    /// Not ya da resim gibi bütün bir nesne.
    Whole {
        page: Option<usize>,
        id: ObjectId,
    },
}

struct Elem {
    id: Option<ObjectId>,
    inline: Option<Dictionary>,
    page: Option<usize>,
    kids: Vec<Kid>,
    /// İçeriğinin bulunduğu ilk ve son sayfa; içeriği yoksa `None`.
    span: Option<(usize, usize)>,
    row: bool,
}

/// Kaynağın etiket ağacı.
#[derive(Default)]
pub(super) struct Tags {
    root: Option<Dictionary>,
    elems: Vec<Elem>,
    tops: Vec<usize>,
    marked: bool,
    ids: HashSet<Vec<u8>>,
    /// Ağacın bir kısmı okunamadı ya da sınırlara takıldı.
    cut: bool,
}

impl Tags {
    pub fn read(doc: &Document, order: &HashMap<ObjectId, usize>) -> Self {
        let mut tags = Tags::default();
        let Ok(cat) = doc.catalog() else { return tags };
        let Some(root) = get_dict(doc, cat, b"StructTreeRoot") else {
            return tags;
        };
        tags.marked = get_dict(doc, cat, b"MarkInfo")
            .is_some_and(|m| matches!(get(doc, m, b"Marked"), Some(Object::Boolean(true))));
        let roles = get_dict(doc, root, b"RoleMap");
        let mut seen = HashSet::new();
        tags.cut = root
            .get(b"K")
            .and_then(Object::as_reference)
            .is_ok_and(|id| unreadable(doc, id));
        for k in list(doc, root, b"K") {
            if let Some(at) = tags.elem(doc, order, roles, k, None, MAX_DEPTH, &mut seen) {
                tags.tops.push(at);
            }
        }
        tags.root = Some(root.clone());
        tags
    }

    #[allow(clippy::too_many_arguments)]
    fn elem(
        &mut self,
        doc: &Document,
        order: &HashMap<ObjectId, usize>,
        roles: Option<&Dictionary>,
        o: &Object,
        above: Option<usize>,
        depth: usize,
        seen: &mut HashSet<ObjectId>,
    ) -> Option<usize> {
        let (id, d) = match o {
            Object::Reference(id) => (Some(*id), doc.get_dictionary(*id).ok()?),
            Object::Dictionary(d) => (None, d),
            _ => return None,
        };
        if id.is_some_and(|id| !seen.insert(id)) {
            return None;
        }
        let Some(depth) = depth
            .checked_sub(1)
            .filter(|_| self.elems.len() < MAX_ELEMS)
        else {
            self.cut = true;
            return None;
        };
        let of = |d: &Dictionary| {
            d.get(b"Pg")
                .ok()
                .and_then(|p| p.as_reference().ok())
                .and_then(|p| order.get(&p).copied())
        };
        let page = of(d).or(above);
        let role = get_name(doc, d, b"S").unwrap_or_default();
        // Kendi ad alanı (`NS`) olan öğe ortak tabloya bakmaz.
        let roles_of = roles.filter(|_| !d.has(b"NS"));
        let standard = roles_of
            .and_then(|r| get_name(doc, r, role))
            .unwrap_or(role);
        if let Some(Object::String(id, _)) = get(doc, d, b"ID") {
            self.ids.insert(id.clone());
        }
        let at = self.elems.len();
        self.elems.push(Elem {
            id,
            inline: id.is_none().then(|| d.clone()),
            page,
            kids: vec![],
            span: None,
            row: standard == b"TR",
        });
        let mut kids = Vec::new();
        let mut span: Option<(usize, usize)> = None;
        for k in list(doc, d, b"K") {
            let (kid, at) = match deref(doc, k) {
                Object::Integer(n) => {
                    let (Some(page), Ok(id)) = (page, u32::try_from(*n)) else {
                        continue;
                    };
                    let stream = None;
                    (Kid::Mark { page, id, stream }, Some((page, page)))
                }
                Object::Dictionary(m) if m.has(b"MCID") => {
                    let id = get(doc, m, b"MCID").and_then(|n| n.as_i64().ok());
                    let (Some(page), Some(Ok(id))) = (of(m).or(page), id.map(u32::try_from)) else {
                        continue;
                    };
                    let stream = m.get(b"Stm").ok().and_then(|s| s.as_reference().ok());
                    (Kid::Mark { page, id, stream }, Some((page, page)))
                }
                Object::Dictionary(m) if m.has(b"Obj") => {
                    let Ok(id) = m.get(b"Obj").and_then(Object::as_reference) else {
                        continue;
                    };
                    let page = of(m).or(page);
                    let everywhere = (0, usize::MAX);
                    (
                        Kid::Whole { page, id },
                        Some(page.map_or(everywhere, |p| (p, p))),
                    )
                }
                Object::Dictionary(_) => {
                    let Some(k) = self.elem(doc, order, roles, k, page, depth, seen) else {
                        continue;
                    };
                    (Kid::Elem(k), self.elems[k].span)
                }
                _ => {
                    self.cut |= k.as_reference().is_ok_and(|id| unreadable(doc, id));
                    continue;
                }
            };
            kids.push(kid);
            span = match (span, at) {
                (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
                (a, b) => a.or(b),
            };
        }
        self.elems[at].kids = kids;
        self.elems[at].span = span;
        Some(at)
    }
}

/// Ölçünlü (ISO 32000-1) yapı etiketi: anlamı tabloda yazmasa da bellidir. PDF 2.0'ın yeni adları sayılmaz:
/// tablodaki karşılıkları, onları tanımayan okuyuculara yol gösterir ve her belgede aynı anlama gelir.
fn standard(name: &[u8]) -> bool {
    const NAMES: &str =
        " Document Part Art Sect Div BlockQuote Caption TOC TOCI Index NonStruct Private \
        P H H1 H2 H3 H4 H5 H6 L LI Lbl LBody Table TR TH TD THead TBody TFoot Span Quote Note \
        Reference BibEntry Code Link Annot Ruby RB RT RP Warichu WT WP Figure Formula Form ";
    let mut names = NAMES.split(' ').filter(|n| !n.is_empty());
    names.any(|n| n.as_bytes() == name)
}

/// Tablodaki adın karşılığı; o da ölçünlü olmayan ve tabloda yazılı bir adsa onunki.
fn meaning<'a>(doc: &'a Document, map: &'a Dictionary, name: &[u8]) -> Option<&'a [u8]> {
    let mut end = get_name(doc, map, name)?;
    for _ in 0..16 {
        match get_name(doc, map, end).filter(|_| !standard(end)) {
            Some(next) => end = next,
            None => break,
        }
    }
    Some(end)
}

/// Tek değer ya da liste olabilen girdi (`K`).
fn list<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Vec<&'a Object> {
    match (get(doc, d, key), d.get(key)) {
        (Some(Object::Array(a)), _) => a.iter().collect(),
        (Some(_), Ok(one)) => vec![one],
        _ => vec![],
    }
}

/// Çıktının etiket ağacı.
#[derive(Default)]
pub(super) struct TagsOut {
    root: Option<ObjectId>,
    tops: Vec<Object>,
    nums: Vec<Object>,
    next: i64,
    roles: Dictionary,
    classes: Dictionary,
    ids: BTreeMap<Vec<u8>, ObjectId>,
    spaces: Vec<Object>,
    /// Etiketsiz belgeden sayfa alındı.
    bare: bool,
}

impl TagsOut {
    /// Kök nesnenin kimliği ve belgenin "etiketli" sayılıp sayılmayacağı.
    pub fn finish(self, out: &mut Document) -> Option<(ObjectId, bool)> {
        let root = self.root.filter(|_| !self.tops.is_empty())?;
        let mut parents = Dictionary::new();
        parents.set("Nums", Object::Array(self.nums));
        let parents = out.add_object(parents);
        let mut d = Dictionary::new();
        d.set("Type", "StructTreeRoot");
        d.set("K", Object::Array(self.tops));
        d.set("ParentTree", parents);
        d.set("ParentTreeNextKey", self.next);
        for (key, v) in [("RoleMap", self.roles), ("ClassMap", self.classes)] {
            if !v.is_empty() {
                d.set(key, v);
            }
        }
        if !self.ids.is_empty() {
            let names = self
                .ids
                .into_iter()
                .flat_map(|(k, v)| {
                    [
                        Object::String(k, StringFormat::Hexadecimal),
                        Object::Reference(v),
                    ]
                })
                .collect();
            let mut tree = Dictionary::new();
            tree.set("Names", Object::Array(names));
            let tree = out.add_object(tree);
            d.set("IDTree", tree);
        }
        if !self.spaces.is_empty() {
            d.set("Namespaces", Object::Array(self.spaces));
        }
        out.objects.insert(root, Object::Dictionary(d));
        Some((root, !self.bare))
    }
}

/// Bir belgenin ağacı taşınırken biriken bağlar.
#[derive(Default)]
struct Weave {
    /// Sayfa ya da akış (yeni) → içindeki parça → öğe.
    marks: BTreeMap<ObjectId, BTreeMap<u32, ObjectId>>,
    wholes: Vec<(ObjectId, ObjectId)>,
    new: HashMap<ObjectId, ObjectId>,
    refs: Vec<(ObjectId, Vec<ObjectId>)>,
    roles: HashMap<Vec<u8>, Vec<u8>>,
    classes: HashMap<Vec<u8>, Vec<u8>>,
    /// Öğe kimlikleri önceki bir belgeninkiyle çakışıyorsa eklenecek son ek.
    suffix: Option<Vec<u8>>,
}

impl Part<'_> {
    /// Kaynağın etiketlerinden alınan sayfalara düşenleri ekler. Sayfalar, notlar ve kullandıkları
    /// nesneler yazıldıktan sonra çağrılır.
    pub fn tags(&mut self, src: &mut Source) {
        let tags = std::mem::take(&mut src.tags);
        if let Some(root) = &tags.root {
            self.weave_all(src, &tags, root);
            if tags.cut {
                self.notes.insert(Note::Tags);
            }
        }
        if tags.root.is_none() || !tags.marked {
            self.tags.bare = true;
        }
        src.tags = tags;
        self.cp.drain(src);
    }

    fn weave_all(&mut self, src: &Source, tags: &Tags, root: &Dictionary) {
        let doc = &src.doc;
        let mut w = Weave::default();
        for (key, role) in [(&b"RoleMap"[..], true), (b"ClassMap", false)] {
            let map = get_dict(doc, root, key);
            for (k, v) in map.into_iter().flatten() {
                // Zincirin sonu yazılır: ara adların anlamı öteki belgede başka olabilir.
                let end = map
                    .filter(|_| role && !self.solo)
                    .and_then(|m| meaning(doc, m, k));
                let v = match end {
                    Some(name) => Object::Name(name.to_vec()),
                    None => self.cp.value(src, v),
                };
                // Ölçünlü ada verilen başka anlam öteki belgelerin etiketlerine geçmesin.
                let redefined = role && !self.solo && standard(k) && end != Some(k);
                let into = if role {
                    &mut self.tags.roles
                } else {
                    &mut self.tags.classes
                };
                let fits = |n: &[u8]| into.get(n).map_or(true, |o| *o == v);
                if !redefined && fits(k) {
                    into.set(k.clone(), v);
                    continue;
                }
                let free = (2..)
                    .map(|n| [&k[..], format!("_{n}").as_bytes()].concat())
                    .find(|n| fits(n))
                    .expect("sonsuz sıra");
                into.set(free.clone(), v);
                let renamed = if role { &mut w.roles } else { &mut w.classes };
                renamed.insert(k.clone(), free);
            }
        }
        if tags.ids.iter().any(|id| self.tags.ids.contains_key(id)) {
            w.suffix = (2..).map(|n| format!("_{n}").into_bytes()).find(|s| {
                !tags
                    .ids
                    .iter()
                    .any(|id| self.tags.ids.contains_key(&[&id[..], s].concat()))
            });
        }
        let mut pages: Vec<usize> = self.own.clone();
        pages.sort_unstable();
        let parent = match self.tags.root {
            Some(id) => id,
            None => self.cp.new_id(),
        };
        self.tags.root = Some(parent);
        for &top in &tags.tops {
            if tags.elems[top].span.is_none() && !self.complete {
                continue;
            }
            if let Some(o) = self.weave(src, tags, &mut w, &pages, top, parent) {
                self.tags.tops.push(o);
            }
        }
        self.tie(src, root, w);
    }

    /// Öğenin çıktıdaki hâli; alınan sayfalarda içeriği yoksa `None`. Özyineleme `MAX_DEPTH` ile
    /// sınırlı (okurken kesildi).
    fn weave(
        &mut self,
        src: &Source,
        tags: &Tags,
        w: &mut Weave,
        pages: &[usize],
        at: usize,
        parent: ObjectId,
    ) -> Option<Object> {
        let e = &tags.elems[at];
        match e.span {
            // İçeriği olmayan öğeyi (boş hücre gibi) çağıran bilerek ister.
            None => {}
            Some((first, last)) => {
                let i = pages.partition_point(|&p| p < first);
                if pages.get(i).is_none_or(|&p| p > last) {
                    return None;
                }
            }
        }
        let d = match e.id {
            Some(id) => src.doc.get_dictionary(id).ok()?,
            None => e.inline.as_ref()?,
        };
        let new = self.cp.new_id();
        let page = |part: &Self, p: usize| {
            pages
                .binary_search(&p)
                .is_ok()
                .then(|| part.kept.get(&p).copied())
                .flatten()
        };
        let mut kids: Vec<Object> = Vec::new();
        // Boş hücre: satırda dolu hücre kaldıysa sütunlar kaymasın diye o da kalır.
        let mut empty: Vec<(usize, usize)> = Vec::new();
        for k in &e.kids {
            match *k {
                Kid::Elem(i) if tags.elems[i].span.is_none() && !self.complete => {
                    if e.row {
                        empty.push((kids.len(), i));
                    }
                }
                Kid::Elem(i) => kids.extend(self.weave(src, tags, w, pages, i, new)),
                Kid::Mark {
                    page: p,
                    id,
                    stream,
                } => {
                    let Some(on) = page(self, p) else { continue };
                    let within = match stream {
                        Some(s) => match self.cp.mapped(s) {
                            Some(s) => s,
                            None => continue,
                        },
                        None => on,
                    };
                    if id <= MAX_MARK {
                        w.marks.entry(within).or_default().insert(id, new);
                    }
                    if stream.is_none() && e.page == Some(p) {
                        kids.push(Object::Integer(i64::from(id)));
                        continue;
                    }
                    let mut m = Dictionary::new();
                    m.set("Type", "MCR");
                    m.set("Pg", on);
                    m.set("MCID", i64::from(id));
                    if stream.is_some() {
                        m.set("Stm", within);
                    }
                    kids.push(Object::Dictionary(m));
                }
                Kid::Whole { page: p, id } => {
                    let on = p.and_then(|p| page(self, p));
                    let Some(o) = self
                        .cp
                        .mapped(id)
                        .filter(|o| (p.is_none() || on.is_some()) && self.cp.out.has_object(*o))
                    else {
                        continue;
                    };
                    w.wholes.push((o, new));
                    let mut m = Dictionary::new();
                    m.set("Type", "OBJR");
                    m.set("Obj", o);
                    if let Some(on) = on {
                        m.set("Pg", on);
                    }
                    kids.push(Object::Dictionary(m));
                }
            }
        }
        if kids.is_empty() && e.span.is_some() {
            return None;
        }
        for (n, (at, i)) in empty.into_iter().enumerate() {
            if let Some(o) = self.weave(src, tags, w, pages, i, new) {
                kids.insert((at + n).min(kids.len()), o);
            }
        }
        const OWN: [&[u8]; 9] = [b"Type", b"S", b"P", b"K", b"Pg", b"ID", b"C", b"A", b"Ref"];
        let mut out = self.cp.dict(src, d, &OWN);
        out.set("Type", "StructElem");
        let role = get_name(&src.doc, d, b"S").unwrap_or(b"Span");
        let renamed = w.roles.get(role).filter(|_| !d.has(b"NS"));
        let role = renamed.map_or(role, |r| r);
        out.set("S", Object::Name(role.to_vec()));
        out.set("P", parent);
        match kids.len() {
            0 => {}
            1 => out.set("K", kids.remove(0)),
            _ => out.set("K", Object::Array(kids)),
        }
        if let Some(on) = e.page.and_then(|p| page(self, p)) {
            out.set("Pg", on);
        }
        if let Some(Object::String(id, f)) = get(&src.doc, d, b"ID") {
            let id = w.suffixed(id);
            self.tags.ids.insert(id.clone(), new);
            out.set("ID", Object::String(id, *f));
        }
        for (key, o) in [("C", d.get(b"C")), ("A", d.get(b"A"))] {
            let Ok(o) = o else { continue };
            let v = if key == "C" {
                w.classed(&src.doc, o)
            } else if w.suffix.is_some() {
                self.attributes(src, w, o)
            } else {
                self.cp.value(src, o)
            };
            if !v.is_null() {
                out.set(key, v);
            }
        }
        let refs: Vec<ObjectId> = list(&src.doc, d, b"Ref")
            .into_iter()
            .filter_map(|o| o.as_reference().ok())
            .collect();
        if !refs.is_empty() {
            w.refs.push((new, refs));
        }
        if let Some(id) = e.id {
            w.new.insert(id, new);
        }
        self.cp.out.objects.insert(new, Object::Dictionary(out));
        Some(Object::Reference(new))
    }

    /// Öğenin özellikleri; tablo başlıklarına giden kimliklere (`Headers`) son ek eklenir.
    fn attributes(&mut self, src: &Source, w: &Weave, o: &Object) -> Object {
        match deref(&src.doc, o) {
            Object::Array(a) => {
                Object::Array(a.iter().map(|o| self.attributes(src, w, o)).collect())
            }
            Object::Dictionary(d) => {
                let mut out = self.cp.dict(src, d, &[b"Headers"]);
                if let Some(Object::Array(ids)) = get(&src.doc, d, b"Headers") {
                    let ids = ids
                        .iter()
                        .filter_map(|o| match deref(&src.doc, o) {
                            Object::String(id, f) => Some(Object::String(w.suffixed(id), *f)),
                            _ => None,
                        })
                        .collect();
                    out.set("Headers", Object::Array(ids));
                }
                Object::Dictionary(out)
            }
            _ => self.cp.value(src, o),
        }
    }

    /// İçerikten öğeye dönüş tablosunu ve öğeler arası başvuruları yazar.
    fn tie(&mut self, src: &Source, root: &Dictionary, w: Weave) {
        let number = |part: &mut Self, on: ObjectId, key: &str, v: Object| {
            let n = part.tags.next;
            let done = match part.cp.out.objects.get_mut(&on) {
                Some(Object::Dictionary(d)) => {
                    d.set(key, n);
                    true
                }
                Some(Object::Stream(s)) => {
                    s.dict.set(key, n);
                    true
                }
                _ => false,
            };
            if done {
                part.tags.next += 1;
                part.tags.nums.push(Object::Integer(n));
                part.tags.nums.push(v);
            }
        };
        for (on, marks) in w.marks {
            let len = marks.last_key_value().map_or(0, |(k, _)| *k as usize + 1);
            let mut list = vec![Object::Null; len];
            for (k, e) in marks {
                list[k as usize] = Object::Reference(e);
            }
            number(self, on, "StructParents", Object::Array(list));
        }
        for (on, e) in w.wholes {
            number(self, on, "StructParent", Object::Reference(e));
        }
        for (at, refs) in w.refs {
            let refs: Vec<Object> = refs
                .iter()
                .filter_map(|r| w.new.get(r).copied().map(Object::Reference))
                .collect();
            if let (false, Ok(d)) = (refs.is_empty(), self.cp.out.get_dictionary_mut(at)) {
                d.set("Ref", Object::Array(refs));
            }
        }
        for ns in list(&src.doc, root, b"Namespaces") {
            let new = ns.as_reference().ok().and_then(|id| self.cp.mapped(id));
            if let Some(new) = new.map(Object::Reference) {
                if !self.tags.spaces.contains(&new) {
                    self.tags.spaces.push(new);
                }
            }
        }
    }
}

impl Weave {
    fn suffixed(&self, id: &[u8]) -> Vec<u8> {
        [id, self.suffix.as_deref().unwrap_or_default()].concat()
    }

    fn classed(&self, doc: &Document, o: &Object) -> Object {
        match deref(doc, o) {
            Object::Name(n) => Object::Name(self.classes.get(n).unwrap_or(n).clone()),
            Object::Array(a) => Object::Array(a.iter().map(|o| self.classed(doc, o)).collect()),
            o => literal(doc, o).unwrap_or(Object::Null),
        }
    }
}
