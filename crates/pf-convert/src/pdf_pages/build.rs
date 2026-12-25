//! Çıktı belgesi: kaynaklardan sayfaları alır, belgenin geneline ait parçaları (form, yer imleri,
//! katmanlar, etiketler, sayfa numaraları, ekler) alınan sayfalara göre yeniden kurar.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use lopdf::{decode_text_string, text_string, Dictionary, Document, Object, ObjectId};
use sha2::{Digest, Sha256};

use super::annots::{annots, bare_looks, Annot};
use super::copy::Copier;
use super::form::FormOut;
use super::labels::{self, Label};
use super::layers::LayersOut;
use super::outline::{self, Mark};
use super::resources::{plain, Names};
use super::source::{deref, get, get_dict, get_name, tree_pairs, Leaf, Source};
use super::tags::TagsOut;
use super::Note;
use crate::compress::pdf::doc as base;
use crate::ConvertError;

/// Okuyucuların 32 bitlik gerçel sayısına sığan en büyük değer (ISO 32000, ek C).
const MAX_REAL: f64 = 3.4e38;

/// Çıktıda bir sayfa.
#[derive(Clone, Copy)]
pub(super) struct Slot {
    /// Çıktıdaki sırası.
    pub at: usize,
    /// Kaynaktaki sırası.
    pub page: usize,
    /// Sayfanın kendi dönüşüne eklenecek açı.
    pub turn: i32,
}

pub(super) struct Builder {
    out: Document,
    tree: ObjectId,
    pages: Vec<ObjectId>,
    labels: Vec<Label>,
    labelled: bool,
    keep_metadata: bool,
    /// Bütün sayfalar tek belgeden.
    solo: bool,
    first: bool,
    form: FormOut,
    layers: LayersOut,
    tags: TagsOut,
    marks: Vec<Mark>,
    files: BTreeMap<String, Object>,
    /// Belgenin geneline ait, olduğu gibi taşınan girdiler (dil, görünüm tercihleri).
    catalog: Dictionary,
    info: Option<Dictionary>,
    notes: BTreeSet<Note>,
    /// Şimdiye kadar alınan akışların boyutu.
    pub bytes: u64,
}

/// Bir kaynaktan alınan sayfaların (her sayfanın bir kopyası) çıktıya yazılması.
pub(super) struct Part<'a> {
    pub cp: Copier<'a>,
    pub ids: &'a [ObjectId],
    tree: ObjectId,
    /// Bu turda alınan sayfaların kaynaktaki sıraları.
    pub own: Vec<usize>,
    /// Kaynaktaki sayfa → çıktıdaki sayfa.
    pub kept: HashMap<usize, ObjectId>,
    /// Belgenin bütün sayfaları alınıyor.
    pub complete: bool,
    /// Çıktının bütün sayfaları bu belgeden.
    pub solo: bool,
    pub needed: Vec<bool>,
    /// Alınan sayfalarda form alanı var.
    pub fields: bool,
    /// Adı değişen kök alanlar ve yazı tipleri.
    pub renames: HashMap<String, String>,
    pub fonts: HashMap<Vec<u8>, Vec<u8>>,
    /// Yalnızca bu turda geçerli bağlar (notlar, alanlar).
    pub scoped: Vec<ObjectId>,
    pub form: &'a mut FormOut,
    pub layers: &'a mut LayersOut,
    pub tags: &'a mut TagsOut,
    pub notes: &'a mut BTreeSet<Note>,
}

impl Builder {
    pub fn new(pages: usize, solo: bool, keep_metadata: bool) -> Self {
        let mut out = Document::new();
        let tree = out.new_object_id();
        Builder {
            pages: (0..pages).map(|_| out.new_object_id()).collect(),
            labels: (0..pages).map(Label::plain).collect(),
            labelled: false,
            out,
            tree,
            keep_metadata,
            solo,
            first: true,
            form: FormOut::default(),
            layers: LayersOut::default(),
            tags: TagsOut::default(),
            marks: vec![],
            files: BTreeMap::new(),
            catalog: Dictionary::new(),
            info: None,
            notes: BTreeSet::new(),
            bytes: 0,
        }
    }

    /// Kaynaktan sayfaları alır. `take`: kaynak bir daha kullanılmayacak. Her kaynak için bir kez
    /// çağrılır.
    pub fn add(
        &mut self,
        src: &mut Source,
        slots: &[Slot],
        take: bool,
    ) -> Result<(), ConvertError> {
        let total = src.pages.len();
        // Aynı sayfa birden çok kez istenmişse her kopya ayrı turda yazılır: notları ve alanları
        // kendine aittir, resimleri ve yazı tipleri ortaktır.
        let mut rounds: Vec<Vec<Slot>> = vec![];
        let mut times: HashMap<usize, usize> = HashMap::new();
        for s in slots {
            let n = times.entry(s.page).or_default();
            if rounds.len() == *n {
                rounds.push(vec![]);
            }
            rounds[*n].push(*s);
            *n += 1;
        }
        let complete = rounds.first().is_some_and(|r| r.len() == total);
        let mut part = Part {
            cp: Copier::new(&mut self.out, take, !complete),
            ids: &self.pages,
            tree: self.tree,
            own: vec![],
            kept: HashMap::new(),
            complete,
            solo: self.solo,
            needed: vec![],
            fields: false,
            renames: HashMap::new(),
            fonts: HashMap::new(),
            scoped: vec![],
            form: &mut self.form,
            layers: &mut self.layers,
            tags: &mut self.tags,
            notes: &mut self.notes,
        };
        let mut first = HashMap::new();
        for (i, round) in rounds.iter().enumerate() {
            part.run(src, round)?;
            if i == 0 {
                let marks = part.marks(src);
                self.marks.extend(marks);
                first = part.kept.clone();
            }
            part.complete = false;
        }
        part.complete = complete;
        // Yinelenen sayfada belgenin geneline ait hedefler ilk kopyayı gösterir.
        part.kept = first;
        part.layers(src);
        if self.first {
            self.catalog = part.catalog(src);
            if self.keep_metadata {
                self.info = src
                    .doc
                    .trailer
                    .get(b"Info")
                    .ok()
                    .and_then(|i| deref(&src.doc, i).as_dict().ok())
                    .map(|d| part.cp.dict(src, d, &PRINT_CLAIMS));
            }
        }
        if part.fields && scripts_lost(&src.doc, self.solo, complete) {
            part.notes.insert(Note::FormScripts);
        }
        if self.solo {
            let solo = part.solo_catalog(src);
            for (k, v) in solo {
                self.catalog.set(k, v);
            }
            // Belgenin XMP'si; bir ölçünlüğe uyduğunu da söylüyorsa artık doğru değildir.
            let xmp = src.doc.catalog().ok().and_then(|c| c.get(b"Metadata").ok());
            if let (true, false, Some(xmp)) = (self.keep_metadata, src.claims, xmp) {
                let xmp = part.cp.value(src, xmp);
                if !xmp.is_null() {
                    self.catalog.set("Metadata", xmp);
                }
            }
        } else {
            if self.catalog.get(b"Lang").ok() != language(&src.doc).as_ref() {
                self.catalog.remove(b"Lang");
            }
            // Okuma yönü bütün belgeye uygulanır: birlikte yazılan soldan sağa sayfaların metnini
            // Chrome tersten kopyalardı.
            if !right_to_left(&src.doc) {
                if let Ok(Object::Dictionary(prefs)) = self.catalog.get_mut(b"ViewerPreferences") {
                    prefs.remove(b"Direction");
                }
            }
        }
        part.files(src, &mut self.files);
        part.cp.drain(src);
        if part.cp.damaged {
            part.notes.insert(Note::Damaged);
        }
        self.bytes += part.cp.bytes;
        if src.claims {
            self.notes.insert(Note::Conformance);
        }
        // İmza bütün belgeyi kapsar: kutusu alınan sayfalarda olmasa da artık geçerli değildir.
        if src.signed {
            self.notes.insert(Note::Signature);
        }
        let ranges = labels::read(&src.doc);
        self.labelled |= !ranges.is_empty();
        for s in slots {
            self.labels[s.at] = labels::at(&ranges, s.page);
        }
        let version = version(&src.doc);
        if self.first || version > self.out.version {
            self.out.version = version;
        }
        self.first = false;
        Ok(())
    }

    /// Belgeyi tamamlar.
    pub fn finish(self) -> (Document, Vec<&'static str>) {
        let Builder {
            mut out,
            tree,
            pages,
            labels,
            labelled,
            keep_metadata,
            form,
            layers,
            tags,
            marks,
            files,
            mut catalog,
            info,
            notes,
            ..
        } = self;
        let mut node = Dictionary::new();
        node.set("Type", "Pages");
        node.set("Count", pages.len() as i64);
        node.set(
            "Kids",
            Object::Array(pages.iter().map(|&id| Object::Reference(id)).collect()),
        );
        out.objects.insert(tree, Object::Dictionary(node));

        catalog.set("Type", "Catalog");
        catalog.set("Pages", tree);
        if let Some(id) = outline::write(&mut out, marks) {
            catalog.set("Outlines", id);
        }
        if let Some(form) = form.finish() {
            let id = out.add_object(form);
            catalog.set("AcroForm", id);
        }
        if let Some(layers) = layers.finish() {
            catalog.set("OCProperties", layers);
        }
        // Boş kalan bölme (yer imleri, katmanlar, ekler) açılışta istenmez.
        let vacant = match catalog.get(b"PageMode").and_then(Object::as_name) {
            Ok(b"UseOutlines") => !catalog.has(b"Outlines"),
            Ok(b"UseOC") => !catalog.has(b"OCProperties"),
            Ok(b"UseAttachments") => files.is_empty(),
            _ => false,
        };
        if vacant {
            catalog.remove(b"PageMode");
        }
        if labelled {
            catalog.set("PageLabels", labels::write(&labels));
        }
        match tags.finish(&mut out) {
            Some((root, marked)) => {
                catalog.set("StructTreeRoot", root);
                if marked {
                    let mut info = Dictionary::new();
                    info.set("Marked", true);
                    catalog.set("MarkInfo", info);
                }
            }
            // Etiket yoksa "etiket sırasıyla gez" ayarı boşa düşer.
            None => {
                for id in &pages {
                    if let Ok(p) = out.get_dictionary_mut(*id) {
                        if p.get(b"Tabs").and_then(Object::as_name).ok() == Some(b"S") {
                            p.remove(b"Tabs");
                        }
                    }
                }
            }
        }
        if !files.is_empty() {
            // Ad ağacı, adların yazılan baytlarına göre sıralı olmalı.
            let mut files: Vec<(Vec<u8>, Object, Object)> = files
                .into_iter()
                .map(|(k, v)| {
                    let k = text_string(&k);
                    (k.as_str().map(<[u8]>::to_vec).unwrap_or_default(), k, v)
                })
                .collect();
            files.sort_by(|a, b| a.0.cmp(&b.0));
            let names = files.into_iter().flat_map(|(_, k, v)| [k, v]).collect();
            let mut list = Dictionary::new();
            list.set("Names", Object::Array(names));
            let list = out.add_object(list);
            let mut all = match catalog.remove(b"Names") {
                Some(Object::Dictionary(d)) => d,
                _ => Dictionary::new(),
            };
            all.set("EmbeddedFiles", list);
            catalog.set("Names", all);
        }
        let root = out.add_object(catalog);
        out.trailer.set("Root", root);
        if let Some(info) = info {
            let id = out.add_object(info);
            out.trailer.set("Info", id);
        }
        tidy(&mut out);
        if keep_metadata {
            out.prune_objects();
        } else {
            base::strip_metadata(&mut out);
        }
        let id = Object::String(identity(&out), lopdf::StringFormat::Hexadecimal);
        out.trailer.set("ID", Object::Array(vec![id.clone(), id]));
        (out, notes.into_iter().map(Note::code).collect())
    }
}

/// Son denetim. Yazılmaktan sonradan vazgeçilen nesneye (düşen bağlantı, imza alanı) giden başvurular
/// silinir; yalnızca kendi başına nesne olabilen akış, bozuk belgede bir sözlüğün içine düşmüşse atılır.
/// Yüzlerce basamaklı (bozuk) sayı sınırlanır: okuyucular onu okuyamaz, nesnenin tamamını atar.
fn tidy(out: &mut Document) {
    fn dict(d: &mut Dictionary, known: &HashSet<ObjectId>) {
        let bad: Vec<Vec<u8>> = d
            .iter_mut()
            .filter_map(|(k, v)| (!keep(v, known)).then(|| k.clone()))
            .collect();
        for k in bad {
            d.remove(&k);
        }
    }
    fn keep(o: &mut Object, known: &HashSet<ObjectId>) -> bool {
        match o {
            Object::Reference(id) => known.contains(id),
            Object::Stream(_) => false,
            Object::Real(f) => {
                *f = if f.is_finite() {
                    f.clamp(-MAX_REAL, MAX_REAL)
                } else {
                    0.0
                };
                true
            }
            Object::Array(a) => {
                for v in a {
                    if !keep(v, known) {
                        *v = Object::Null;
                    }
                }
                true
            }
            Object::Dictionary(d) => {
                dict(d, known);
                true
            }
            _ => true,
        }
    }
    let known: HashSet<ObjectId> = out.objects.keys().copied().collect();
    for o in out.objects.values_mut() {
        match o {
            Object::Stream(s) => dict(&mut s.dict, &known),
            o => {
                if !keep(o, &known) {
                    *o = Object::Null;
                }
            }
        }
    }
}

/// Dört sayılık alan, başvuruları izlenmiş; değilse `None`.
fn rectangle(doc: &Document, o: &Object) -> Option<Object> {
    let a = deref(doc, o).as_array().ok()?;
    let sides: Vec<Object> = a
        .iter()
        .take(4)
        .map(|v| deref(doc, v).clone())
        .filter(|v| match v {
            Object::Integer(_) => true,
            Object::Real(f) => f.abs() <= MAX_REAL,
            _ => false,
        })
        .collect();
    (sides.len() == 4).then_some(Object::Array(sides))
}

/// Belge kimliği: içerikten türetilir, bilgisayarla ya da saatle ilgisi yoktur.
fn identity(out: &Document) -> Vec<u8> {
    let mut h = Sha256::new();
    for (id, o) in &out.objects {
        h.update(id.0.to_le_bytes());
        if let Object::Stream(s) = o {
            h.update((s.content.len() as u64).to_le_bytes());
            let edge = s.content.len().min(4096);
            h.update(&s.content[..edge]);
            h.update(&s.content[s.content.len() - edge..]);
        }
    }
    h.finalize()[..16].to_vec()
}

/// Belgenin PDF sürümü (katalogdaki, başlıktakinden yeniyse odur); en az 1.5.
fn version(doc: &Document) -> String {
    let own = doc
        .catalog()
        .ok()
        .and_then(|c| get_name(doc, c, b"Version"))
        .map(|v| String::from_utf8_lossy(v).into_owned());
    own.into_iter()
        .chain([doc.version.clone()])
        .filter(|v| matches!(v.as_bytes(), [b'1', b'.', b'0'..=b'7'] | [b'2', b'.', b'0']))
        .fold("1.5".to_string(), String::max)
}

fn language(doc: &Document) -> Option<Object> {
    get(doc, doc.catalog().ok()?, b"Lang")
        .filter(|l| matches!(l, Object::String(..)))
        .cloned()
}

/// Belge sağdan sola okunuyor (Arapça, İbranice gibi).
fn right_to_left(doc: &Document) -> bool {
    let prefs = |c| get_dict(doc, c, b"ViewerPreferences");
    let way = doc
        .catalog()
        .ok()
        .and_then(prefs)
        .and_then(|p| get_name(doc, p, b"Direction"));
    way == Some(b"R2L")
}

/// Baskı ölçünlüğüne (PDF/X, PDF/VT) uyulduğunu söyleyen belge bilgileri.
const PRINT_CLAIMS: [&[u8]; 3] = [
    b"GTS_PDFXVersion",
    b"GTS_PDFXConformance",
    b"GTS_PDFVTVersion",
];

/// Belge bir arşiv, erişilebilirlik ya da baskı ölçünlüğüne (PDF/A, PDF/UA, PDF/X …) uyduğunu söylüyor
/// mu.
pub(super) fn conformance(doc: &Document) -> bool {
    let info = doc.trailer.get(b"Info").ok();
    if info
        .and_then(|i| deref(doc, i).as_dict().ok())
        .is_some_and(|i| PRINT_CLAIMS.iter().any(|k| i.has(k)))
    {
        return true;
    }
    let xmp = doc
        .catalog()
        .ok()
        .and_then(|c| get(doc, c, b"Metadata"))
        .and_then(|m| m.as_stream().ok())
        .and_then(|s| plain(doc, s))
        .unwrap_or_default();
    [&b"pdfaid:part"[..], b"pdfuaid:part", b"ISO_PDFEVersion"]
        .iter()
        .chain(&PRINT_CLAIMS)
        .any(|k| xmp.windows(k.len()).any(|w| w == *k))
}

/// Belgenin geneline ait betiklerden taşınmayan var mı: ortak işlevler (`Names`) yalnızca belgenin
/// kendi sayfalarıyla, açılışta ve olaylarda çalışanlar yalnızca belge bütünse kalır.
fn scripts_lost(doc: &Document, solo: bool, complete: bool) -> bool {
    let Ok(cat) = doc.catalog() else { return false };
    let shared = get_dict(doc, cat, b"Names").is_some_and(|n| get(doc, n, b"JavaScript").is_some());
    let opening = get_dict(doc, cat, b"OpenAction")
        .is_some_and(|a| get_name(doc, a, b"S") == Some(b"JavaScript"));
    let events = get_dict(doc, cat, b"AA").is_some_and(|a| !a.is_empty());
    (shared && !solo) || ((opening || events) && !(solo && complete))
}

impl Part<'_> {
    fn run(&mut self, src: &mut Source, slots: &[Slot]) -> Result<(), ConvertError> {
        for id in self.scoped.drain(..) {
            self.cp.bind(id, None);
        }
        self.renames.clear();
        self.own = slots.iter().map(|s| s.page).collect();
        for s in slots {
            self.kept.insert(s.page, self.ids[s.at]);
            if let Some(id) = src.pages[s.page].id {
                self.cp.bind(id, Some(self.ids[s.at]));
            }
        }
        let lists: Vec<Vec<Annot>> = slots
            .iter()
            .map(|s| annots(src, &src.pages[s.page], &mut self.cp.damaged))
            .collect();
        let widgets: Vec<ObjectId> = lists
            .iter()
            .flatten()
            .filter_map(|a| a.widget(&src.doc))
            .collect();
        self.plan_form(src, &widgets);
        self.bind_annots(src, &lists);
        let mut written = HashSet::new();
        for (s, list) in slots.iter().zip(&lists) {
            let looks = bare_looks(&src.doc, list);
            let notes = self.write_annots(src, s, list, &mut written);
            let page = self.page(src, s, notes, &looks)?;
            self.cp
                .out
                .objects
                .insert(self.ids[s.at], Object::Dictionary(page));
        }
        self.finish_form(src, &written);
        self.cp.drain(src);
        self.tags(src);
        Ok(())
    }

    fn page(
        &mut self,
        src: &Source,
        slot: &Slot,
        annots: Vec<Object>,
        looks: &[ObjectId],
    ) -> Result<Dictionary, ConvertError> {
        // `B` makale akışı, `Thumb` eski küçük resim, `DPart` ve `SeparationInfo` belgenin başka
        // sayfalarına bağlıdır.
        const OWN: [&[u8]; 15] = [
            b"Type",
            b"Parent",
            b"Resources",
            b"MediaBox",
            b"CropBox",
            b"Rotate",
            b"Annots",
            b"AA",
            b"B",
            b"Thumb",
            b"DPart",
            b"SeparationInfo",
            b"StructParents",
            b"PresSteps",
            b"ID",
        ];
        let doc = &src.doc;
        let leaf: &Leaf = &src.pages[slot.page];
        let d = leaf.dict(doc).ok_or(ConvertError::Decode)?;
        let mut out = self.cp.dict(src, d, &OWN);
        out.set("Type", "Page");
        out.set("Parent", self.tree);
        // Boyutu yazılmamış ya da bozuk sayfayı okuyucular Letter sayar.
        let letter = || Object::Array([0, 0, 612, 792].map(Object::from).to_vec());
        let area = |at, key: &[u8]| leaf.inherited(doc, at, key).and_then(|o| rectangle(doc, o));
        let media = area(leaf.media_at, b"MediaBox");
        out.set("MediaBox", media.unwrap_or_else(letter));
        if let Some(v) = area(leaf.crop_at, b"CropBox") {
            out.set("CropBox", v);
        }
        let turn = (leaf.rotate + i64::from(slot.turn)).rem_euclid(360);
        if turn != 0 {
            out.set("Rotate", turn);
        }
        let resources = match leaf.inherited(doc, leaf.resources_at, b"Resources") {
            Some(r) if deref(doc, r).as_dict().is_ok() => {
                let names = if self.cp.partial {
                    self.used_names(src, d, looks)
                } else {
                    None
                };
                let home = leaf.resources_at.filter(|at| Some(*at) != leaf.id);
                self.cp.resources(src, r, names, home)
            }
            _ => Object::Dictionary(Dictionary::new()),
        };
        out.set("Resources", resources);
        if let Some(v) = d.get(b"AA").ok().and_then(|o| self.triggers(src, o)) {
            out.set("AA", v);
        }
        if !annots.is_empty() {
            out.set("Annots", Object::Array(annots));
        }
        Ok(out)
    }

    /// Sayfanın içeriğinde geçen adlar; içeriğin bir kısmı açılamıyorsa `None`.
    fn used_names(&self, src: &Source, d: &Dictionary, looks: &[ObjectId]) -> Option<Names> {
        let doc = &src.doc;
        let mut names = Names::new();
        let parts: Vec<&Object> = match (get(doc, d, b"Contents"), d.get(b"Contents")) {
            (Some(Object::Array(a)), _) => a.iter().collect(),
            (Some(_), Ok(one)) => vec![one],
            _ => vec![],
        };
        for id in parts
            .iter()
            .filter_map(|o| doc.dereference(o).ok()?.0)
            .chain(looks.iter().copied())
        {
            if doc.get_object(id).is_ok_and(|o| o.as_stream().is_ok()) {
                names.extend(src.names.of(doc, id)?.iter().cloned());
            }
        }
        Some(names)
    }

    /// İlk belgenin görünüm tercihleri ve dili.
    fn catalog(&mut self, src: &Source) -> Dictionary {
        let mut out = Dictionary::new();
        let Ok(cat) = src.doc.catalog() else {
            return out;
        };
        for key in ["PageLayout", "PageMode"] {
            if let Some(v) = get_name(&src.doc, cat, key.as_bytes()) {
                out.set(key, Object::Name(v.to_vec()));
            }
        }
        if let Some(lang) = language(&src.doc) {
            out.set("Lang", lang);
        }
        if let Some(v) = get_dict(&src.doc, cat, b"ViewerPreferences") {
            // Yazdırılacak sayfa aralığı artık başka sayfaları gösterirdi.
            let prefs = self.cp.dict(src, v, &[b"PrintPageRange"]);
            if !prefs.is_empty() {
                out.set("ViewerPreferences", prefs);
            }
        }
        out
    }

    /// Yalnızca tek belgeden sayfa alınıyorsa anlamı değişmeyen girdiler: çıktı rengi, bağlantıların
    /// kök adresi, adlı hedefler, formun ortak betikleri; belge bütünse açılışta gidilecek sayfa,
    /// çalışacak betik ve belgenin bağlı dosyaları (e-faturada faturanın verisi).
    fn solo_catalog(&mut self, src: &Source) -> Dictionary {
        let mut out = Dictionary::new();
        let Ok(cat) = src.doc.catalog() else {
            return out;
        };
        for key in ["OutputIntents", "URI"] {
            if let Some(v) = cat.get(key.as_bytes()).ok().map(|v| self.cp.value(src, v)) {
                if !v.is_null() {
                    out.set(key, v);
                }
            }
        }
        if self.complete {
            let open = cat.get(b"OpenAction").ok();
            let open = open.and_then(|o| self.dest(src, o).or_else(|| self.action(src, o)));
            let events = cat.get(b"AA").ok().and_then(|o| self.triggers(src, o));
            let tied = cat.get(b"AF").ok().map(|v| self.cp.value(src, v));
            let tied = tied.filter(|v| !v.is_null());
            for (key, v) in [("OpenAction", open), ("AA", events), ("AF", tied)] {
                if let Some(v) = v {
                    out.set(key, v);
                }
            }
        }
        let mut names = Dictionary::new();
        if let Some(v) = self.places(src) {
            names.set("Dests", self.cp.out.add_object(v));
        }
        if self.fields {
            let scripts = get_dict(&src.doc, cat, b"Names")
                .and_then(|n| n.get(b"JavaScript").ok())
                .map(|v| self.cp.value(src, v));
            if let Some(v) = scripts.filter(|v| !v.is_null()) {
                names.set("JavaScript", v);
            }
        }
        if !names.is_empty() {
            out.set("Names", names);
        }
        out
    }

    /// Belgeye eklenmiş dosyalar: belge bütünüyle alınıyorsa taşınır, yoksa bildirilir.
    fn files(&mut self, src: &Source, files: &mut BTreeMap<String, Object>) {
        let doc = &src.doc;
        let Ok(cat) = doc.catalog() else { return };
        let tree = get_dict(doc, cat, b"Names").and_then(|n| get_dict(doc, n, b"EmbeddedFiles"));
        let mut all = tree.map_or(vec![], |t| tree_pairs(doc, t, b"Names"));
        // Yalnızca bağlı dosyalar arasında yazılı olanlar da ektir.
        if let Some(Object::Array(tied)) = get(doc, cat, b"AF") {
            let listed: HashSet<ObjectId> = all.iter().flat_map(|f| f.1.as_reference()).collect();
            for f in tied {
                let Ok(id) = f.as_reference() else { continue };
                let Ok(d) = doc.get_dictionary(id) else {
                    continue;
                };
                if !listed.contains(&id) {
                    let name = get(doc, d, b"UF").or_else(|| get(doc, d, b"F"));
                    all.push((name.unwrap_or(&Object::Null), f));
                }
            }
        }
        if all.is_empty() {
            return;
        }
        if !self.complete {
            self.notes.insert(Note::Attachments);
            return;
        }
        // Adın denenecek sıradaki numarası: on binlerce aynı adlı ekte her seferinde baştan sayılmaz.
        let mut next: HashMap<String, u32> = HashMap::new();
        for (name, file) in all {
            let v = self.cp.value(src, file);
            if v.is_null() {
                continue;
            }
            let name = decode_text_string(name).unwrap_or_default();
            let mut free = name.clone();
            if files.contains_key(&free) {
                let n = next.entry(name.clone()).or_insert(2);
                while files.contains_key(&free) {
                    free = format!("{name} ({n})");
                    *n += 1;
                }
            }
            files.insert(free, v);
        }
    }
}
