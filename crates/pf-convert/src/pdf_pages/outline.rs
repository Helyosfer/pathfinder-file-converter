//! Yer imleri. Gösterdiği sayfa alınan yer imi kalır; sayfası alınmayan ama altında kalanı olan başlık,
//! altındaki ilk yer iminin sayfasını gösterir; ötekiler düşer.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::build::Part;
use super::source::{get, get_dict, get_name, literal, unreadable, Source};

const MAX_ITEMS: usize = 200_000;
const MAX_DEPTH: usize = 48;

struct Item {
    title: Object,
    dest: Option<Object>,
    action: Option<Object>,
    look: Dictionary,
    open: bool,
    kids: Vec<Item>,
}

/// Kaynağın yer imi ağacı.
pub(super) struct Outline {
    items: Vec<Item>,
    /// Zincirin bir halkası okunamadı (ondan sonrakiler bilinmiyor) ya da sınır aşıldı.
    cut: bool,
}

impl Outline {
    pub fn read(doc: &Document) -> Self {
        let first = doc
            .catalog()
            .ok()
            .and_then(|c| get_dict(doc, c, b"Outlines"))
            .and_then(|o| o.get(b"First").ok()?.as_reference().ok());
        let (mut seen, mut cut) = (HashSet::new(), false);
        let items = siblings(doc, first, MAX_DEPTH, &mut seen, &mut cut);
        Outline { items, cut }
    }
}

fn siblings(
    doc: &Document,
    mut next: Option<ObjectId>,
    depth: usize,
    seen: &mut HashSet<ObjectId>,
    cut: &mut bool,
) -> Vec<Item> {
    let mut out = Vec::new();
    while let Some(id) = next {
        if seen.len() >= MAX_ITEMS {
            *cut = true;
            break;
        }
        if !seen.insert(id) {
            break;
        }
        let Ok(d) = doc.get_dictionary(id) else {
            *cut |= unreadable(doc, id);
            break;
        };
        next = d.get(b"Next").ok().and_then(|n| n.as_reference().ok());
        let first = d.get(b"First").ok().and_then(|n| n.as_reference().ok());
        let kids = match depth.checked_sub(1) {
            Some(depth) => siblings(doc, first, depth, seen, cut),
            None => {
                *cut |= first.is_some();
                vec![]
            }
        };
        let mut look = Dictionary::new();
        for key in [&b"C"[..], b"F"] {
            if let Some(v) = d.get(key).ok().and_then(|v| literal(doc, v)) {
                look.set(key, v);
            }
        }
        out.push(Item {
            title: match get(doc, d, b"Title") {
                Some(t @ Object::String(..)) => t.clone(),
                _ => Object::string_literal(""),
            },
            dest: d.get(b"Dest").ok().cloned(),
            action: d.get(b"A").ok().cloned(),
            look,
            open: matches!(get(doc, d, b"Count"), Some(Object::Integer(n)) if *n > 0),
            kids,
        });
    }
    out
}

/// Çıktının bir yer imi. `link`: `Dest` ya da `A` girdisi.
pub(super) struct Mark {
    title: Object,
    link: Option<(&'static str, Object)>,
    look: Dictionary,
    open: bool,
    kids: Vec<Mark>,
}

impl Part<'_> {
    pub fn marks(&mut self, src: &Source) -> Vec<Mark> {
        let mut pages = false;
        let marks = self.kept_marks(src, &src.outline.items, &mut pages);
        self.cp.damaged |= src.outline.cut;
        // Hiçbir yer imi alınan sayfaları göstermiyorsa geriye kalan (web adresi gibi) yer imleri de
        // bu sayfaların değildir.
        if pages || self.complete {
            marks
        } else {
            vec![]
        }
    }

    fn kept_marks(&mut self, src: &Source, items: &[Item], pages: &mut bool) -> Vec<Mark> {
        let mut out = Vec::new();
        for it in items {
            let kids = self.kept_marks(src, &it.kids, pages);
            let action = match &it.action {
                Some(a) if !self.is_page_action(src, a) => self.action(src, a).map(|v| ("A", v)),
                a => a
                    .as_ref()
                    .and_then(|a| self.action(src, a))
                    .map(|v| ("A", v))
                    .inspect(|_| *pages = true),
            };
            let mut link = it
                .dest
                .as_ref()
                .and_then(|d| self.dest(src, d))
                .map(|v| ("Dest", v))
                .inspect(|_| *pages = true)
                .or(action);
            let had = it.dest.is_some() || it.action.is_some();
            if link.is_none() {
                // Kaynakta da hedefi olmayan başlık, belgenin tamamı alınıyorsa olduğu gibi kalır.
                if kids.is_empty() && (had || !self.complete) {
                    continue;
                }
                if had {
                    link = first_link(&kids);
                }
            }
            out.push(Mark {
                title: it.title.clone(),
                link,
                look: it.look.clone(),
                open: it.open,
                kids,
            });
        }
        out
    }

    fn is_page_action(&self, src: &Source, a: &Object) -> bool {
        src.doc
            .dereference(a)
            .ok()
            .and_then(|(_, a)| a.as_dict().ok())
            .is_some_and(|a| get_name(&src.doc, a, b"S") == Some(b"GoTo"))
    }
}

fn first_link(marks: &[Mark]) -> Option<(&'static str, Object)> {
    marks
        .iter()
        .find_map(|m| m.link.clone().or_else(|| first_link(&m.kids)))
}

/// Yer imlerini belgeye yazar; kök sözlüğün kimliği.
pub(super) fn write(out: &mut Document, marks: Vec<Mark>) -> Option<ObjectId> {
    if marks.is_empty() {
        return None;
    }
    let root = out.new_object_id();
    let (first, last, count) = level(out, marks, root);
    let mut d = Dictionary::new();
    d.set("Type", "Outlines");
    d.set("First", first);
    d.set("Last", last);
    d.set("Count", count);
    out.objects.insert(root, Object::Dictionary(d));
    Some(root)
}

/// Aynı düzeydeki yer imleri: ilk, son ve görünen (kapalı başlıkların altı hariç) yer imi sayısı.
fn level(out: &mut Document, marks: Vec<Mark>, parent: ObjectId) -> (ObjectId, ObjectId, i64) {
    let ids: Vec<ObjectId> = marks.iter().map(|_| out.new_object_id()).collect();
    let mut shown = 0;
    for (i, m) in marks.into_iter().enumerate() {
        let mut d = m.look;
        d.set("Title", m.title);
        d.set("Parent", parent);
        if i > 0 {
            d.set("Prev", ids[i - 1]);
        }
        if let Some(next) = ids.get(i + 1) {
            d.set("Next", *next);
        }
        if let Some((key, v)) = m.link {
            d.set(key, v);
        }
        shown += 1;
        if !m.kids.is_empty() {
            let (first, last, below) = level(out, m.kids, ids[i]);
            d.set("First", first);
            d.set("Last", last);
            d.set("Count", if m.open { below } else { -below });
            if m.open {
                shown += below;
            }
        }
        out.objects.insert(ids[i], Object::Dictionary(d));
    }
    (ids[0], ids[ids.len() - 1], shown)
}
