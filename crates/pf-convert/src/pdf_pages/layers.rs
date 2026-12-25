//! Katmanlar (isteğe bağlı içerik): hangi katmanın açık, hangisinin kapalı olduğu belgenin genelinde
//! yazılıdır. Taşınmazsa gizli katmanlar görünür olurdu.

use std::collections::HashSet;

use lopdf::{Dictionary, Object, ObjectId};

use super::build::Part;
use super::source::{deref, get, get_dict, get_name, Source};

const MAX_DEPTH: usize = 32;
/// Bir belgenin listelerinde bakılan en çok girdi. Listeler birbirini, bozuk dosyada kendini de
/// gösterebilir: kendini iki kez içeren liste her derinlikte ikiye katlanır.
const MAX_ENTRIES: usize = 200_000;

/// Listelerin gezilmesi.
struct Walk<'a> {
    left: usize,
    /// İçinde bulunulan listeler; biri yeniden gelirse açılmaz.
    path: Vec<&'a [Object]>,
    /// Sınır yüzünden bakılmayan girdi kaldı.
    cut: bool,
}

impl Walk<'_> {
    /// `n` girdiye daha bakılabilir mi.
    fn take(&mut self, n: usize) -> bool {
        self.cut |= self.left < n;
        self.left = self.left.saturating_sub(n);
        !self.cut
    }
}

#[derive(Default)]
pub(super) struct LayersOut {
    all: Vec<Object>,
    off: Vec<Object>,
    order: Vec<Object>,
    locked: Vec<Object>,
    radio: Vec<Object>,
    auto: Vec<Object>,
}

impl LayersOut {
    pub fn finish(self) -> Option<Dictionary> {
        if self.all.is_empty() {
            return None;
        }
        let mut config = Dictionary::new();
        for (key, v) in [
            ("OFF", self.off),
            ("Order", self.order),
            ("Locked", self.locked),
            ("RBGroups", self.radio),
            ("AS", self.auto),
        ] {
            if !v.is_empty() {
                config.set(key, Object::Array(v));
            }
        }
        let mut d = Dictionary::new();
        d.set("OCGs", Object::Array(self.all));
        d.set("D", config);
        Some(d)
    }
}

impl Part<'_> {
    /// Alınan sayfaların kullandığı katmanları ve durumlarını ekler. Nesneler kopyalandıktan sonra
    /// çağrılır: kopyalanmamış katman kullanılmıyor demektir.
    pub fn layers(&mut self, src: &Source) {
        let doc = &src.doc;
        let Some(props) = doc
            .catalog()
            .ok()
            .and_then(|c| get_dict(doc, c, b"OCProperties"))
        else {
            return;
        };
        let ids = |d: &Dictionary, key: &[u8]| -> Vec<ObjectId> {
            match get(doc, d, key) {
                Some(Object::Array(a)) => a.iter().filter_map(|o| o.as_reference().ok()).collect(),
                _ => vec![],
            }
        };
        if self.complete {
            // Belge bütünüyle alınıyorsa hiçbir sayfanın kullanmadığı katmanlar da listede kalır.
            for id in ids(props, b"OCGs") {
                self.cp.value(src, &Object::Reference(id));
            }
        }
        let empty = Dictionary::new();
        let config = get_dict(doc, props, b"D").unwrap_or(&empty);
        let on: HashSet<ObjectId> = ids(config, b"ON").into_iter().collect();
        let mut off = ids(config, b"OFF");
        if get_name(doc, config, b"BaseState") == Some(b"OFF") {
            off.extend(ids(props, b"OCGs").iter().filter(|id| !on.contains(id)));
        }
        let kept = |list: Vec<ObjectId>, into: &mut Vec<Object>, cp: &super::copy::Copier| {
            let mut seen = HashSet::new();
            let new = list.into_iter().filter_map(|id| cp.mapped(id));
            into.extend(new.filter(|id| seen.insert(*id)).map(Object::Reference));
        };
        let cp = &self.cp;
        kept(ids(props, b"OCGs"), &mut self.layers.all, cp);
        kept(off, &mut self.layers.off, cp);
        kept(ids(config, b"Locked"), &mut self.layers.locked, cp);
        let mut walk = Walk {
            left: MAX_ENTRIES,
            path: vec![],
            cut: false,
        };
        if let Some(Object::Array(a)) = get(doc, config, b"Order") {
            let order = self.order(src, a, MAX_DEPTH, &mut walk);
            self.layers.order.extend(order);
        }
        if let Some(Object::Array(groups)) = get(doc, config, b"RBGroups") {
            for g in groups {
                if !walk.take(1) {
                    break;
                }
                if let Object::Array(g) = deref(doc, g) {
                    let g = self.order(src, g, 1, &mut walk);
                    if g.len() > 1 {
                        self.layers.radio.push(Object::Array(g));
                    }
                }
            }
        }
        if let Some(Object::Array(uses)) = get(doc, config, b"AS") {
            for u in uses {
                let Ok(u) = deref(doc, u).as_dict() else {
                    continue;
                };
                let all = get(doc, u, b"OCGs").and_then(|a| a.as_array().ok());
                if !walk.take(1 + all.map_or(0, Vec::len)) {
                    break;
                }
                let mut list = Vec::new();
                kept(ids(u, b"OCGs"), &mut list, &self.cp);
                if !list.is_empty() {
                    let mut u = self.cp.dict(src, u, &[b"OCGs"]);
                    u.set("OCGs", Object::Array(list));
                    self.layers.auto.push(Object::Dictionary(u));
                }
            }
        }
        self.cp.damaged |= walk.cut;
    }

    /// Katman listesinin sırası: alınmayan katmanlar ve boş kalan öbekler atlanır.
    fn order<'a>(
        &self,
        src: &'a Source,
        list: &'a [Object],
        depth: usize,
        walk: &mut Walk<'a>,
    ) -> Vec<Object> {
        let mut out = Vec::new();
        if walk.path.iter().any(|p| std::ptr::eq(*p, list)) {
            return out;
        }
        walk.path.push(list);
        for o in list {
            if !walk.take(1) {
                break;
            }
            match o {
                Object::Reference(id) if self.cp.mapped(*id).is_some() => {
                    out.extend(self.cp.mapped(*id).map(Object::Reference));
                }
                Object::String(..) => out.push(o.clone()),
                o => {
                    if let (Object::Array(a), Some(depth)) =
                        (deref(&src.doc, o), depth.checked_sub(1))
                    {
                        let sub = self.order(src, a, depth, walk);
                        // Yalnızca başlığı kalan öbek boştur.
                        if sub.iter().any(|o| !matches!(o, Object::String(..))) {
                            out.push(Object::Array(sub));
                        }
                    }
                }
            }
        }
        walk.path.pop();
        out
    }
}
