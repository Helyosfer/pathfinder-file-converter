//! Sayfadaki notlar: bağlantılar, form kutuları, yorumlar, damgalar.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::build::{Part, Slot};
use super::source::{get, get_dict, get_name, literal, unreadable, Leaf, Source};
use super::Note;

/// Bir sayfada bakılacak en çok not.
const MAX_ANNOTS: usize = 200_000;

pub(super) struct Annot {
    id: Option<ObjectId>,
    /// Sözlüğü doğrudan `Annots` listesinde duran not.
    inline: Option<Dictionary>,
}

impl Annot {
    fn dict<'a>(&'a self, doc: &'a Document) -> Option<&'a Dictionary> {
        match self.id {
            Some(id) => doc.get_dictionary(id).ok(),
            None => self.inline.as_ref(),
        }
    }

    pub fn widget(&self, doc: &Document) -> Option<ObjectId> {
        let d = self.dict(doc)?;
        (get_name(doc, d, b"Subtype") == Some(b"Widget"))
            .then_some(self.id)
            .flatten()
    }
}

/// `lost`: listedeki bir not okunamadı ya da sınır aşıldı.
pub(super) fn annots(src: &Source, page: &Leaf, lost: &mut bool) -> Vec<Annot> {
    let doc = &src.doc;
    let Some(Object::Array(list)) = page.dict(doc).and_then(|d| get(doc, d, b"Annots")) else {
        return vec![];
    };
    *lost |= list.len() > MAX_ANNOTS;
    list.iter()
        .take(MAX_ANNOTS)
        .filter_map(|o| {
            // Bozuk belgede sayfa ya da katalog da not olarak listelenebiliyor.
            let (id, d) = match o {
                Object::Reference(id) if src.order.contains_key(id) => return None,
                Object::Reference(id) => {
                    *lost |= unreadable(doc, *id);
                    (Some(*id), doc.get_dictionary(*id).ok()?)
                }
                Object::Dictionary(d) => (None, d),
                _ => return None,
            };
            get_name(doc, d, b"Subtype")?;
            Some(Annot {
                id,
                inline: id.is_none().then(|| d.clone()),
            })
        })
        .collect()
}

/// Kendi kaynak sözlüğü olmayan görünüm akışları: adlarını sayfanın kaynaklarında ararlar.
pub(super) fn bare_looks(doc: &Document, annots: &[Annot]) -> Vec<ObjectId> {
    let mut out = Vec::new();
    for d in annots.iter().filter_map(|a| a.dict(doc)) {
        let Some(ap) = get_dict(doc, d, b"AP") else {
            continue;
        };
        let looks = ap.iter().flat_map(|(_, v)| match doc.dereference(v) {
            Ok((_, Object::Dictionary(states))) => states.iter().map(|(_, s)| s).collect(),
            _ => vec![v],
        });
        for o in looks {
            if let Ok((Some(id), Object::Stream(s))) = doc.dereference(o) {
                if !s.dict.has(b"Resources") {
                    out.push(id);
                }
            }
        }
    }
    out
}

impl Part<'_> {
    /// Bütün sayfaların notlarına çıktıdaki kimliklerini verir: birbirlerine (yorum → açılır penceresi,
    /// alan → kutusu) yazılmadan önce bağlanabilsinler.
    pub fn bind_annots(&mut self, src: &Source, lists: &[Vec<Annot>]) {
        for id in lists.iter().flatten().filter_map(|a| a.id) {
            // Aynı not birden çok sayfanın listesinde olabilir: bir kez yazılır.
            if self.cp.mapped(id).is_none() {
                let new = self.cp.new_id();
                self.cp.bind(id, Some(new));
                self.scoped.push(id);
            }
        }
        for (i, n) in src.form.nodes.iter().enumerate() {
            if self.needed[i] && self.cp.mapped(n.id).is_none() {
                let new = self.cp.new_id();
                self.cp.bind(n.id, Some(new));
                self.scoped.push(n.id);
            }
        }
    }

    /// Sayfanın notlarını yazar; çıktıdaki listesini döner.
    pub fn write_annots(
        &mut self,
        src: &Source,
        slot: &Slot,
        list: &[Annot],
        written: &mut HashSet<ObjectId>,
    ) -> Vec<Object> {
        let page = self.ids[slot.at];
        let mut out = Vec::new();
        for a in list {
            let Some(d) = a.dict(&src.doc) else { continue };
            let new = match a.id {
                Some(id) => match self.cp.mapped(id) {
                    Some(new) if written.contains(&id) => {
                        out.push(Object::Reference(new));
                        continue;
                    }
                    Some(new) => new,
                    None => continue,
                },
                None => self.cp.new_id(),
            };
            let made = if self.is_signature(src, a, d) {
                self.notes.insert(Note::Signature);
                self.stamp(src, d, page)
            } else {
                self.live_note(src, a.id, d, page)
            };
            match (made, a.id) {
                (Some(d), id) => {
                    self.cp.out.objects.insert(new, Object::Dictionary(d));
                    out.push(Object::Reference(new));
                    written.extend(id);
                }
                (None, Some(id)) => self.cp.bind(id, None),
                (None, None) => {}
            }
        }
        out
    }

    fn is_signature(&self, src: &Source, a: &Annot, d: &Dictionary) -> bool {
        if get_name(&src.doc, d, b"Subtype") != Some(b"Widget") {
            return false;
        }
        let up = d.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
        let node =
            a.id.and_then(|id| src.form.find(id))
                .or_else(|| src.form.find(up?));
        match node {
            Some(at) => src.form.signed(&src.doc, at),
            None => {
                get_name(&src.doc, d, b"FT") == Some(b"Sig") && get(&src.doc, d, b"V").is_some()
            }
        }
    }

    /// Notun çıktıdaki sözlüğü. Alınmayan sayfaya giden bağlantı `None`: tıklanınca bir şey yapmayan
    /// ölü bir kutu bırakılmaz.
    fn live_note(
        &mut self,
        src: &Source,
        id: Option<ObjectId>,
        d: &Dictionary,
        page: ObjectId,
    ) -> Option<Dictionary> {
        let out = self.note(src, id, d, Some(page));
        let link = get_name(&src.doc, d, b"Subtype") == Some(b"Link");
        let had = d.has(b"A") || d.has(b"Dest");
        let has = out.has(b"A") || out.has(b"Dest");
        (!link || !had || has).then_some(out)
    }

    /// Not ya da form alanı sözlüğü. Not olmayan alanda `page` yoktur.
    pub fn note(
        &mut self,
        src: &Source,
        id: Option<ObjectId>,
        d: &Dictionary,
        page: Option<ObjectId>,
    ) -> Dictionary {
        const OWN: [&[u8]; 7] = [b"P", b"Kids", b"A", b"AA", b"Dest", b"StructParent", b"DA"];
        let mut out = self.cp.dict(src, d, &OWN);
        if let Some(p) = page {
            out.set("P", p);
        }
        if let Some(v) = d.get(b"Dest").ok().and_then(|o| self.dest(src, o)) {
            out.set("Dest", v);
        }
        if let Some(v) = d.get(b"A").ok().and_then(|o| self.action(src, o)) {
            out.set("A", v);
        }
        if let Some(v) = d.get(b"AA").ok().and_then(|o| self.triggers(src, o)) {
            out.set("AA", v);
        }
        if let Some(da) = d.get(b"DA").ok().and_then(|o| literal(&src.doc, o)) {
            out.set("DA", self.restyled(&da));
        }
        if let Some(at) = id.and_then(|id| src.form.find(id)) {
            self.field_keys(src, at, d, &mut out);
        }
        out
    }
}
