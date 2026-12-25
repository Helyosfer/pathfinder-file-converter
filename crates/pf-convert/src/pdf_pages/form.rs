//! Form alanları. Alan ağacı (`AcroForm` → `Fields` → `Kids`) yukarıdan aşağıya okunur; çıktıya
//! yalnızca alınan sayfalarda kutusu olan alanlar ve onların üst düğümleri girer.
//!
//! - İki belgede aynı adlı alan tek alan sayılır ve değerleri birleşirdi: sonra gelen belgenin en
//!   üstteki alanı yeniden adlandırılır (`ad` → `ad_2`).
//! - Alanların yazı tipi (`DA`) adları ortak sözlükten (`DR`) çözülür; farklı yazı tipine aynı adı
//!   veren belgede ad değiştirilir.
//! - İmza alanının değeri çıktıya girmez; imzanın sayfadaki görüntüsü sıradan bir damga olarak kalır.

use std::collections::{HashMap, HashSet};

use lopdf::{decode_text_string, text_string, Dictionary, Document, Object, ObjectId};

use super::build::Part;
use super::resources::{scan, Names};
use super::source::{deref, get, get_dict, get_name, literal, Source};

const MAX_NODES: usize = 500_000;
const MAX_DEPTH: usize = 64;

pub(super) struct Node {
    pub id: ObjectId,
    pub parent: Option<usize>,
    pub kids: Vec<usize>,
    /// Çıktının alan listesine girer mi. Formu olan belgede listede unutulmuş (ya da listesi bozuk)
    /// alanlar da girer: okuyucular onları sayfalardaki kutulardan bulur.
    pub listed: bool,
}

#[derive(Default)]
pub(super) struct Form {
    pub dict: Option<Dictionary>,
    pub nodes: Vec<Node>,
    index: HashMap<ObjectId, usize>,
}

/// Alan ya da kutu sözlüğü. Bozuk belgelerde alanın üstü olarak sayfanın (türü yazılmamış da olabilir) ya
/// da formun kendisi yazılabiliyor.
fn field(doc: &Document, id: ObjectId) -> Option<&Dictionary> {
    doc.get_dictionary(id).ok().filter(|d| {
        !d.has(b"Annots")
            && !d.has(b"Fields")
            && !matches!(
                get_name(doc, d, b"Type"),
                Some(b"Page" | b"Pages" | b"Catalog" | b"StructElem" | b"Font")
            )
    })
}

impl Form {
    pub fn read(doc: &Document) -> Self {
        let mut form = Form {
            dict: doc
                .catalog()
                .ok()
                .and_then(|c| get_dict(doc, c, b"AcroForm"))
                .cloned(),
            ..Form::default()
        };
        let roots: Vec<ObjectId> = match form.dict.as_ref().and_then(|d| get(doc, d, b"Fields")) {
            Some(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
            _ => vec![],
        };
        for id in roots {
            if form.has(id) {
                continue;
            }
            // Listede alanın kendisi yerine kutuları yazılı olabilir: en üstteki alandan başlanır.
            let (chain, mut top) = form.above(doc, id);
            for id in chain.into_iter().rev() {
                top = form.find(id).or_else(|| form.grow(doc, id, top));
            }
        }
        form
    }

    /// `id`den yukarı, ağaçta yeri olmayan alanlar (kendisi dahil) ve vardıkları, ağaçtaki alan.
    fn above(&self, doc: &Document, id: ObjectId) -> (Vec<ObjectId>, Option<usize>) {
        let mut chain = vec![id];
        while chain.len() <= MAX_DEPTH {
            let d = doc.get_dictionary(chain[chain.len() - 1]);
            let up = d.and_then(|d| d.get(b"Parent")?.as_reference());
            let Ok(up) = up else { break };
            if let Some(at) = self.find(up) {
                return (chain, Some(at));
            }
            if chain.contains(&up) || field(doc, up).is_none() {
                break;
            }
            chain.push(up);
        }
        (chain, None)
    }

    /// Alanı ve altındakileri ekler; ağaçtaki yerini döner.
    fn grow(&mut self, doc: &Document, root: ObjectId, parent: Option<usize>) -> Option<usize> {
        let mut stack = vec![(root, parent, 0usize)];
        while let Some((id, parent, depth)) = stack.pop() {
            if self.index.contains_key(&id) || self.nodes.len() >= MAX_NODES || depth > MAX_DEPTH {
                continue;
            }
            let Some(d) = field(doc, id) else { continue };
            let at = self.push(id, parent, true);
            if let Some(Object::Array(kids)) = get(doc, d, b"Kids") {
                for k in kids.iter().rev() {
                    if let Ok(k) = k.as_reference() {
                        stack.push((k, Some(at), depth + 1));
                    }
                }
            }
        }
        self.find(root)
    }

    fn push(&mut self, id: ObjectId, parent: Option<usize>, listed: bool) -> usize {
        let at = self.nodes.len();
        self.nodes.push(Node {
            id,
            parent,
            kids: vec![],
            listed,
        });
        self.index.insert(id, at);
        if let Some(p) = parent {
            self.nodes[p].kids.push(at);
        }
        at
    }

    pub fn has(&self, id: ObjectId) -> bool {
        self.index.contains_key(&id)
    }

    pub fn find(&self, id: ObjectId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    /// Ağaçta yeri olmayan kutu (`Kids`'e yazılmamış ya da form sözlüğü eksik): `Parent` zinciriyle
    /// bağlanır.
    pub fn adopt(&mut self, doc: &Document, widget: ObjectId) -> usize {
        let (chain, mut top) = self.above(doc, widget);
        let listed = top.map_or(self.dict.is_some(), |t| self.nodes[t].listed);
        for id in chain.into_iter().rev() {
            top = Some(self.push(id, top, listed));
        }
        top.expect("zincirde en az kutunun kendisi var")
    }

    /// Düğümde ya da üstlerinde yazılı değer.
    fn inherited<'a>(&self, doc: &'a Document, mut at: usize, key: &[u8]) -> Option<&'a Object> {
        for _ in 0..=MAX_DEPTH {
            let n = &self.nodes[at];
            if let Some(v) = doc.get_dictionary(n.id).ok().and_then(|d| get(doc, d, key)) {
                return Some(v);
            }
            at = n.parent?;
        }
        None
    }

    /// Değeri dolu imza alanı mı (kutusu da sayılır).
    pub fn signed(&self, doc: &Document, at: usize) -> bool {
        self.inherited(doc, at, b"FT")
            .and_then(|o| o.as_name().ok())
            == Some(b"Sig")
            && self.inherited(doc, at, b"V").is_some()
    }

    /// Belgede değeri dolu bir imza alanı var mı.
    pub fn any_signed(&self, doc: &Document) -> bool {
        (0..self.nodes.len()).any(|i| self.signed(doc, i))
    }
}

/// Çıktının formu.
#[derive(Default)]
pub(super) struct FormOut {
    fields: Vec<Object>,
    /// Önceki belgelerin kök alan adları ve her adın denenecek sıradaki numarası.
    names: HashSet<String>,
    next: HashMap<String, usize>,
    fonts: Dictionary,
    extra: Dictionary,
    /// İlk formun varsayılan görünümü ve hizası; başka belgenin alanlarına kendi değeri yazılır.
    defaults: Option<(Option<Object>, Option<Object>)>,
    need_appearances: bool,
    order: Vec<Object>,
}

impl FormOut {
    pub fn finish(self) -> Option<Dictionary> {
        if self.fields.is_empty() {
            return None;
        }
        let mut d = Dictionary::new();
        d.set("Fields", Object::Array(self.fields));
        let mut dr = self.extra;
        if !self.fonts.is_empty() {
            dr.set("Font", self.fonts);
        }
        if !dr.is_empty() {
            d.set("DR", dr);
        }
        let (da, q) = self.defaults.unwrap_or_default();
        if let Some(da) = da {
            d.set("DA", da);
        }
        if let Some(q) = q {
            d.set("Q", q);
        }
        if self.need_appearances {
            d.set("NeedAppearances", true);
        }
        if !self.order.is_empty() {
            d.set("CO", Object::Array(self.order));
        }
        Some(d)
    }
}

impl Part<'_> {
    /// Alınan kutuların (`widgets`) alanlarını ve üstlerini belirler, adlarını ve yazı tiplerini
    /// ayarlar. Dolu imza alanları dışarıda kalır.
    pub fn plan_form(&mut self, src: &mut Source, widgets: &[ObjectId]) {
        let found: Vec<usize> = widgets
            .iter()
            .map(|&w| {
                src.form
                    .find(w)
                    .unwrap_or_else(|| src.form.adopt(&src.doc, w))
            })
            .collect();
        let src = &*src;
        let form = &src.form;
        self.needed = vec![false; form.nodes.len()];
        // Belgenin tamamı alınıyorsa kutusu olmayan (gizli) alanlar da kalır. Üst düğümler ancak
        // altlarında kalan varsa girer.
        let all = (0..form.nodes.len())
            .filter(|&i| self.complete && form.nodes[i].listed && form.nodes[i].kids.is_empty());
        for start in found.into_iter().chain(all) {
            if form.signed(&src.doc, start) {
                continue;
            }
            let mut at = Some(start);
            let free = |i: usize| !src.order.contains_key(&form.nodes[i].id);
            while let Some(i) = at.filter(|&i| !self.needed[i] && free(i)) {
                self.needed[i] = true;
                at = form.nodes[i].parent;
            }
        }
        if self.needed.contains(&true) {
            self.fields = true;
            self.plan_names(src);
            self.plan_fonts(src);
        }
    }

    fn roots<'s>(&self, src: &'s Source) -> Vec<(usize, &'s Dictionary)> {
        (0..src.form.nodes.len())
            .filter(|&i| self.needed[i] && src.form.nodes[i].parent.is_none())
            .filter_map(|i| Some((i, src.doc.get_dictionary(src.form.nodes[i].id).ok()?)))
            .collect()
    }

    fn plan_names(&mut self, src: &Source) {
        let mut own = HashSet::new();
        for (_, d) in self.roots(src) {
            if let Some(n) = get(&src.doc, d, b"T").and_then(|t| decode_text_string(t).ok()) {
                own.insert(n);
            }
        }
        let mut sorted: Vec<&String> = own.iter().collect();
        sorted.sort();
        for name in sorted {
            if self.form.names.contains(name) {
                let from = self.form.next.get(name).copied().unwrap_or(2);
                let (n, free) = (from..)
                    .map(|n| (n, format!("{name}_{n}")))
                    .find(|(_, n)| !self.form.names.contains(n) && !own.contains(n))
                    .expect("sonsuz sıra");
                self.form.next.insert(name.clone(), n + 1);
                self.renames.insert(name.clone(), free);
            }
        }
        let taken: Vec<String> = own
            .iter()
            .map(|n| self.renames.get(n).unwrap_or(n).clone())
            .collect();
        self.form.names.extend(taken);
    }

    /// Alanların andığı yazı tiplerini çıktının ortak sözlüğüne ekler.
    fn plan_fonts(&mut self, src: &Source) {
        let Some(form) = &src.form.dict else { return };
        let doc = &src.doc;
        let mut used = Names::new();
        let mut note = |d: &Dictionary| {
            match get(doc, d, b"DA") {
                Some(Object::String(da, _)) => scan(da, &mut used),
                // Kurala aykırı ama okuyucuların kabul ettiği yazım: dizgi yerine ad.
                Some(Object::Name(da)) => scan(&[b"/", &da[..]].concat(), &mut used),
                _ => {}
            }
        };
        note(form);
        for (i, n) in src.form.nodes.iter().enumerate() {
            if let (true, Ok(d)) = (self.needed[i], doc.get_dictionary(n.id)) {
                note(d);
            }
        }
        let Some(dr) = get_dict(doc, form, b"DR") else {
            return;
        };
        let mut used: Vec<Vec<u8>> = used.into_iter().collect();
        used.sort();
        for name in used {
            if self.fonts.contains_key(&name) {
                continue;
            }
            let Some(font) = get_dict(doc, dr, b"Font").and_then(|f| f.get(&name).ok()) else {
                continue;
            };
            let known = self.form.fonts.get(&name).ok().cloned();
            if let Some(known) = &known {
                let same = match font {
                    Object::Reference(id) => {
                        self.cp.mapped(*id).map(Object::Reference).as_ref() == Some(known)
                    }
                    _ => false,
                };
                if same || alike(self.cp.out, known, doc, font, 16, &mut 4000) {
                    if let (Object::Reference(old), Object::Reference(new)) = (font, known) {
                        self.cp.bind(*old, Some(*new));
                    }
                    continue;
                }
            }
            let free = match known {
                None => name.clone(),
                Some(_) => (2..)
                    .map(|n| [&name[..], format!("_{n}").as_bytes()].concat())
                    .find(|n| !self.form.fonts.has(n))
                    .expect("sonsuz sıra"),
            };
            let v = self.cp.value(src, font);
            if v.is_null() {
                continue;
            }
            if free != name {
                self.fonts.insert(name, free.clone());
            }
            self.form.fonts.set(free, v);
        }
        if let (true, Ok(e)) = (self.form.extra.is_empty(), dr.get(b"Encoding")) {
            let v = self.cp.value(src, e);
            if !v.is_null() {
                self.form.extra.set("Encoding", v);
            }
        }
    }

    /// Alanın kendine özgü girdileri: kalan çocuklar, yeni ad, yazı tipi ve varsayılanlar.
    pub fn field_keys(&mut self, src: &Source, at: usize, d: &Dictionary, out: &mut Dictionary) {
        let doc = &src.doc;
        let node = &src.form.nodes[at];
        let kids: Vec<Object> = node
            .kids
            .iter()
            .filter(|&&k| self.needed[k])
            .filter_map(|&k| self.cp.mapped(src.form.nodes[k].id))
            .map(Object::Reference)
            .collect();
        // Kaynakta çocuk listesi olmayan kutuya, onu üstü sayan başka kutular yüzünden liste eklenmez.
        if !kids.is_empty() && (d.has(b"Kids") || !d.has(b"Rect")) {
            out.set("Kids", Object::Array(kids));
        }
        // Üstü alan olmayan (bozuk belgede sayfanın kendisi) ya da ağaçta yeri olmayan.
        if node.parent.is_none_or(|p| !self.needed[p]) {
            out.remove(b"Parent");
        }
        if node.parent.is_some() {
            return;
        }
        if let Some(t @ Object::String(..)) = get(doc, d, b"T") {
            out.set("T", self.renamed(t));
        }
        let own = self.defaults(src);
        match &self.form.defaults {
            None => self.form.defaults = Some(own),
            Some(first) if *first == own => {}
            Some((_, q)) => {
                // Hizası yazılmamış form sola yaslıdır; ilk formunki ona geçmesin.
                let q = (*q != own.1).then(|| own.1.unwrap_or(Object::Integer(0)));
                for (key, v) in [("DA", own.0), ("Q", q)] {
                    match v {
                        Some(v) if !out.has(key.as_bytes()) => out.set(key, v),
                        _ => {}
                    }
                }
            }
        }
    }

    fn defaults(&self, src: &Source) -> (Option<Object>, Option<Object>) {
        let Some(form) = &src.form.dict else {
            return (None, None);
        };
        let own = |key: &[u8]| literal(&src.doc, form.get(key).ok()?);
        (own(b"DA").map(|da| self.restyled(&da)), own(b"Q"))
    }

    /// Görünüm dizgisindeki (`/Helv 12 Tf 0 g`) yazı tipi adı değiştiyse yenisiyle.
    pub fn restyled(&self, da: &Object) -> Object {
        let Object::String(text, f) = da else {
            return da.clone();
        };
        if self.fonts.is_empty() {
            return da.clone();
        }
        let mut out = Vec::with_capacity(text.len());
        let mut rest = &text[..];
        while let Some(p) = rest.iter().position(|&c| c == b'/') {
            out.extend_from_slice(&rest[..=p]);
            rest = &rest[p + 1..];
            let len = rest
                .iter()
                .position(|c| c.is_ascii_whitespace() || b"/[]()<>".contains(c))
                .unwrap_or(rest.len());
            let name = &rest[..len];
            out.extend_from_slice(self.fonts.get(name).map_or(name, |n| n));
            rest = &rest[len..];
        }
        out.extend_from_slice(rest);
        Object::String(out, *f)
    }

    /// Alanın tam adındaki kök yeniden adlandırıldıysa yeni ad.
    pub fn renamed(&self, name: &Object) -> Object {
        let Ok(full) = decode_text_string(name) else {
            return name.clone();
        };
        let root = full.split('.').next().unwrap_or_default();
        match self.renames.get(&full).or_else(|| self.renames.get(root)) {
            Some(new) if self.renames.contains_key(&full) => text_string(new),
            Some(new) => text_string(&format!("{new}{}", &full[root.len()..])),
            None => name.clone(),
        }
    }

    /// Kutusu olmayan düğümleri yazar, kökleri formun listesine ekler.
    pub fn finish_form(&mut self, src: &Source, written: &HashSet<ObjectId>) {
        for (i, n) in src.form.nodes.iter().enumerate() {
            let (true, Some(new)) = (self.needed[i], self.cp.mapped(n.id)) else {
                continue;
            };
            if !written.contains(&n.id) {
                if let Ok(d) = src.doc.get_dictionary(n.id) {
                    let d = self.note(src, Some(n.id), d, None);
                    self.cp.out.objects.insert(new, Object::Dictionary(d));
                }
            }
            if n.parent.is_none() && n.listed {
                self.form.fields.push(Object::Reference(new));
            }
        }
        let Some(form) = &src.form.dict else { return };
        if matches!(
            get(&src.doc, form, b"NeedAppearances"),
            Some(Object::Boolean(true))
        ) && self.needed.contains(&true)
        {
            self.form.need_appearances = true;
        }
        if let Some(Object::Array(order)) = get(&src.doc, form, b"CO") {
            for id in order.iter().filter_map(|o| o.as_reference().ok()) {
                let calc = |d: &Dictionary| matches!(d.get(b"AA"), Ok(Object::Dictionary(aa)) if aa.has(b"C"));
                if let Some(new) = self.cp.mapped(id) {
                    // Hesap betiği atılan alan sıradan da çıkar.
                    if self.cp.out.get_dictionary(new).is_ok_and(calc) {
                        self.form.order.push(Object::Reference(new));
                    }
                }
            }
        }
        if form.has(b"XFA") && (self.needed.contains(&true) || src.form.nodes.is_empty()) {
            // XFA bütün formun ayrı bir tanımıdır, kısmen ya da birleştirilerek yaşamaz.
            self.notes.insert(super::Note::FormScripts);
        }
    }

    /// Dolu imza kutusunun yerine geçen damga: görüntüsü aynı, imza değil. Görüntüsü yoksa `None`.
    pub fn stamp(&mut self, src: &Source, d: &Dictionary, page: ObjectId) -> Option<Dictionary> {
        let doc = &src.doc;
        let ap = get_dict(doc, d, b"AP")?;
        let look = match get(doc, ap, b"N")? {
            Object::Stream(_) => ap.get(b"N").ok()?,
            Object::Dictionary(states) => states.get(get_name(doc, d, b"AS")?).ok()?,
            _ => return None,
        };
        let id = look.as_reference().ok()?;
        let form = deref(doc, look).as_stream().ok()?;
        let visible = |o: Option<&Object>| {
            let Some(Object::Array(a)) = o else {
                return false;
            };
            let n: Vec<f64> = a
                .iter()
                .filter_map(|v| deref(doc, v).as_float_f64().ok())
                .collect();
            matches!(n[..], [x0, y0, x1, y1] if (x1 - x0).abs() > 0.5 && (y1 - y0).abs() > 0.5)
        };
        if !visible(get(doc, d, b"Rect")) || !visible(get(doc, &form.dict, b"BBox")) {
            return None;
        }
        let new = self.cp.value(src, &Object::Reference(id));
        let mut normal = Dictionary::new();
        normal.set("N", new);
        let flags = match get(doc, d, b"F") {
            Some(Object::Integer(f)) => *f,
            _ => 4,
        };
        let mut out = Dictionary::new();
        out.set("Type", "Annot");
        out.set("Subtype", "Stamp");
        out.set("Rect", self.cp.value(src, d.get(b"Rect").ok()?));
        out.set("AP", normal);
        // Salt okunur, yeri ve içeriği kilitli.
        out.set("F", flags | 64 | 128 | 512);
        out.set("P", page);
        Some(out)
    }
}

/// İki belgedeki nesneler aynı şeyi mi anlatıyor (yazı tipi karşılaştırması). Derinlik ya da bakılan
/// nesne sayısı (`budget`) aşılırsa farklı sayılır.
fn alike(
    a_doc: &Document,
    a: &Object,
    b_doc: &Document,
    b: &Object,
    depth: usize,
    budget: &mut usize,
) -> bool {
    let (Some(depth), Some(left)) = (depth.checked_sub(1), budget.checked_sub(1)) else {
        return false;
    };
    *budget = left;
    let mut dicts = |x: &Dictionary, y: &Dictionary| {
        let own = |d: &Dictionary| d.iter().filter(|(k, _)| *k != b"Length").count();
        own(x) == own(y)
            && x.iter().filter(|(k, _)| *k != b"Length").all(|(k, v)| {
                y.get(k)
                    .is_ok_and(|w| alike(a_doc, v, b_doc, w, depth, budget))
            })
    };
    match (deref(a_doc, a), deref(b_doc, b)) {
        (Object::Dictionary(x), Object::Dictionary(y)) => dicts(x, y),
        (Object::Stream(x), Object::Stream(y)) => x.content == y.content && dicts(&x.dict, &y.dict),
        (Object::Array(x), Object::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(v, w)| alike(a_doc, v, b_doc, w, depth, budget))
        }
        (Object::String(x, _), Object::String(y, _)) => x == y,
        (x, y) => x == y,
    }
}
