//! Nesneleri kaynak belgeden çıktıya taşıma: yalnızca alınan sayfalardan ulaşılanlar, her biri bir
//! kez. Başka sayfalara, sayfa ağacına ya da başka sayfaların notlarına giden başvurular izlenmez;
//! böylece bir sayfa belgenin geri kalanını yanında sürüklemez.

use std::collections::HashMap;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::resources::{close, glyphs, is_content, Names, KINDS};
use super::source::{deref, get_dict, get_name, unreadable, Source};

pub(super) struct Copier<'a> {
    pub out: &'a mut Document,
    /// Kaynaktaki nesne → çıktıdaki nesne; `None`: çıktıya giremez.
    map: HashMap<ObjectId, Option<ObjectId>>,
    queue: Vec<(ObjectId, ObjectId)>,
    /// Sayfa ağacının bir düğümünde doğrudan yazılı kaynak sözlüğü → çıktıdaki ortak nesne.
    homes: HashMap<ObjectId, ObjectId>,
    /// Kaynak bir daha kullanılmayacak: akışlar kopyalanmaz, ondan alınır (bellek ikiye katlanmaz).
    take: bool,
    /// Belgenin yalnızca bir kısmı alınıyor: kullanılmayan kaynaklar ayıklanır.
    pub partial: bool,
    /// Sayfaların kullandığı bir nesne dosyada var ama okunamıyor: yeri boş kalır, bildirilir.
    pub damaged: bool,
    /// Taşınan akışların toplam boyutu.
    pub bytes: u64,
}

impl<'a> Copier<'a> {
    pub fn new(out: &'a mut Document, take: bool, partial: bool) -> Self {
        Copier {
            out,
            map: HashMap::new(),
            queue: Vec::new(),
            homes: HashMap::new(),
            take,
            partial,
            damaged: false,
            bytes: 0,
        }
    }

    /// Nesnenin çıktıdaki karşılığını önceden belirler.
    pub fn bind(&mut self, old: ObjectId, new: Option<ObjectId>) {
        self.map.insert(old, new);
    }

    /// Çıktıya girmiş nesnenin karşılığı; girmemişse `None` (kopyalanmaz).
    pub fn mapped(&self, old: ObjectId) -> Option<ObjectId> {
        self.map.get(&old).copied().flatten()
    }

    pub fn new_id(&mut self) -> ObjectId {
        self.out.new_object_id()
    }

    /// Nesnenin çıktıdaki kimliği; ilk kez isteniyorsa kopyalanmak üzere sıraya girer.
    fn refer(&mut self, src: &Source, id: ObjectId) -> Option<ObjectId> {
        if let Some(new) = self.map.get(&id) {
            return *new;
        }
        let new = match src.doc.objects.get(&id) {
            None => {
                self.damaged |= unreadable(&src.doc, id);
                None
            }
            Some(Object::Null) => None,
            // Başvurunun başvurusu: zincirin ucundaki nesneye bağlanır.
            Some(o @ Object::Reference(_)) => match src.doc.dereference(o) {
                Ok((Some(end), _)) => self.refer(src, end),
                _ => None,
            },
            Some(Object::Dictionary(d)) if blocked(src, id, d) => None,
            // Dosyanın iç düzenine ait akışlar; yazıcı bunları kendisi üretir.
            Some(Object::Stream(s)) if s.dict.has_type(b"ObjStm") || s.dict.has_type(b"XRef") => {
                None
            }
            Some(_) => {
                let new = self.out.new_object_id();
                self.queue.push((id, new));
                Some(new)
            }
        };
        self.map.insert(id, new);
        new
    }

    /// Değerin çıktıdaki karşılığı; çıktıya giremeyen başvuru `null` olur.
    pub fn value(&mut self, src: &Source, o: &Object) -> Object {
        match o {
            Object::Reference(id) => self.refer(src, *id).map_or(Object::Null, Object::Reference),
            Object::Array(a) => Object::Array(a.iter().map(|v| self.value(src, v)).collect()),
            Object::Dictionary(d) => Object::Dictionary(self.dict(src, d, &[])),
            o => o.clone(),
        }
    }

    /// Sözlüğün `skip` dışındaki girdileri. Çıktıya giremeyen nesneye başvuran girdi düşer.
    pub fn dict(&mut self, src: &Source, d: &Dictionary, skip: &[&[u8]]) -> Dictionary {
        let mut out = Dictionary::new();
        for (k, v) in d {
            if skip.contains(&k.as_slice()) {
                continue;
            }
            match self.value(src, v) {
                Object::Null if matches!(v, Object::Reference(_)) => {}
                v => out.set(k.clone(), v),
            }
        }
        out
    }

    /// Kaynak sözlüğü. Belgenin bir kısmı alınıyorsa yalnızca `names`'te adı geçenler (`names`
    /// yoksa içerik açılamamıştır: hepsi kalır). `home`: sayfanın bu sözlüğü miras aldığı üst düğüm.
    pub fn resources(
        &mut self,
        src: &Source,
        o: &Object,
        names: Option<Names>,
        home: Option<ObjectId>,
    ) -> Object {
        let (Some(mut names), Ok(r), true) = (names, deref(&src.doc, o).as_dict(), self.partial)
        else {
            return self.whole(src, o, home);
        };
        // Varsayılan renk uzayları içerikte adları geçmeden kullanılır.
        names.extend(["DefaultGray", "DefaultRGB", "DefaultCMYK"].map(|n| n.as_bytes().to_vec()));
        let doc = &src.doc;
        let unused = |names: &Names| {
            KINDS.iter().any(|k| {
                get_dict(doc, r, k).is_some_and(|d| d.iter().any(|(n, _)| !names.contains(n)))
            })
        };
        // Ayıklanacak bir şey yoksa sözlük (varsa) başka sayfalarla paylaşılmaya devam eder.
        if !close(doc, &src.names, r, &mut names) || !unused(&names) {
            return self.whole(src, o, home);
        }
        let mut out = Dictionary::new();
        for (k, v) in r {
            let sub = KINDS
                .contains(&k.as_slice())
                .then(|| deref(doc, v).as_dict().ok())
                .flatten();
            let v = match sub {
                None => self.value(src, v),
                Some(sub) => {
                    let mut used = Dictionary::new();
                    for (n, v) in sub.iter().filter(|(n, _)| names.contains(*n)) {
                        let v = self.value(src, v);
                        if !v.is_null() {
                            used.set(n.clone(), v);
                        }
                    }
                    if used.is_empty() {
                        continue;
                    }
                    Object::Dictionary(used)
                }
            };
            out.set(k.clone(), v);
        }
        Object::Dictionary(out)
    }

    /// Kaynak sözlüğünün tamamı. Üst düğümde doğrudan yazılıysa onu miras alan sayfalar tek bir nesneyi
    /// gösterir: her sayfaya yeniden yazılsaydı uzun sözlük binlerce kez çoğalırdı.
    fn whole(&mut self, src: &Source, o: &Object, home: Option<ObjectId>) -> Object {
        let Some(home) = home.filter(|_| o.as_dict().is_ok()) else {
            return self.value(src, o);
        };
        let shared = match self.homes.get(&home) {
            Some(id) => *id,
            None => {
                let v = self.value(src, o);
                let id = self.out.add_object(v);
                self.homes.insert(home, id);
                id
            }
        };
        Object::Reference(shared)
    }

    /// Sıradaki nesneleri ve onların başvurduklarını kopyalar.
    pub fn drain(&mut self, src: &mut Source) {
        while let Some((old, new)) = self.queue.pop() {
            let object = match src.doc.objects.get(&old) {
                Some(Object::Stream(s)) => {
                    let image = get_name(&src.doc, &s.dict, b"Subtype") == Some(b"Image");
                    if self.partial && !image {
                        // İçerik kaynaktan alınınca bir daha okunamaz; adları şimdi öğrenilir.
                        src.names.of(&src.doc, old);
                    }
                    let mut dict = self.stream_dict(src, old, &s.dict);
                    let content = match src.doc.objects.get_mut(&old) {
                        Some(Object::Stream(s)) if self.take => std::mem::take(&mut s.content),
                        Some(Object::Stream(s)) => s.content.clone(),
                        _ => Vec::new(),
                    };
                    dict.set("Length", content.len() as i64);
                    self.bytes += content.len() as u64;
                    Object::Stream(Stream {
                        dict,
                        content,
                        allows_compression: true,
                        start_position: None,
                    })
                }
                Some(Object::Dictionary(d)) if self.partial && d.has(b"CharProcs") => {
                    Object::Dictionary(self.type3(src, d))
                }
                Some(o) => self.value(src, o),
                None => Object::Null,
            };
            self.out.objects.insert(new, object);
        }
    }

    fn stream_dict(&mut self, src: &Source, old: ObjectId, d: &Dictionary) -> Dictionary {
        let own = (self.partial && is_content(&src.doc, d))
            .then(|| d.get(b"Resources").ok())
            .flatten();
        let mut out = self.dict(
            src,
            d,
            &[b"Length", b"StructParent", b"StructParents", b"Resources"],
        );
        if let Some(r) = own {
            let names = src.names.of(&src.doc, old).map(|n| (*n).clone());
            let r = self.resources(src, r, names, None);
            out.set("Resources", r);
        } else if let Ok(r) = d.get(b"Resources") {
            let r = self.value(src, r);
            if !r.is_null() {
                out.set("Resources", r);
            }
        }
        out
    }

    fn type3(&mut self, src: &Source, d: &Dictionary) -> Dictionary {
        let mut out = self.dict(src, d, &[b"Resources"]);
        if let Ok(r) = d.get(b"Resources") {
            let mut names = Some(Names::new());
            for id in glyphs(&src.doc, d) {
                match (src.names.of(&src.doc, id), names.as_mut()) {
                    (Some(n), Some(all)) => all.extend(n.iter().cloned()),
                    _ => names = None,
                }
            }
            let r = self.resources(src, r, names, None);
            if !r.is_null() {
                out.set("Resources", r);
            }
        }
        out
    }
}

/// Başka bir sayfaya ya da belgenin geneline ait nesne mi: izlenirse belgenin geri kalanı da gelirdi.
/// Alınan sayfaların notları ve alanları önceden `bind` ile bağlanır, buraya düşmez.
fn blocked(src: &Source, id: ObjectId, d: &Dictionary) -> bool {
    if src.order.contains_key(&id) || src.form.has(id) {
        return true;
    }
    // Değerlere de bakılır: harfleri adıyla tutan yazı tipi sözlüğünde de `S`, `P`, `K` olabilir.
    let name = |k: &[u8]| d.get(k).and_then(Object::as_name).ok();
    let ty = name(b"Type");
    let structure = name(b"S").is_some() && d.has(b"P") && (d.has(b"K") || d.has(b"Pg"));
    let note = name(b"Subtype").is_some() && d.has(b"Rect");
    structure
        || note
        || matches!(
            ty,
            Some(
                b"Page"
                    | b"Pages"
                    | b"Catalog"
                    | b"Outlines"
                    | b"StructTreeRoot"
                    | b"StructElem"
                    | b"Thread"
                    | b"Bead"
            )
        )
}
