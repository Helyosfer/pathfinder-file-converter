//! Belge içi hedefler ve eylemler. Adlı hedefler çözülüp doğrudan sayfaya bağlanır (iki belgede aynı
//! ad farklı yeri gösterebilir); alınmayan sayfaya giden hedef düşer.

use std::collections::HashMap;

use lopdf::{decode_text_string, Dictionary, Document, Object, ObjectId, StringFormat};

use super::build::Part;
use super::source::{deref, get, get_dict, get_name, tree_pairs, Source};
use super::Note;

/// Bir nesnedeki zincirli eylemlerin (`Next`) en çok sayısı ve derinliği.
const MAX_ACTIONS: usize = 256;
const MAX_CHAIN: usize = 16;

/// Belgenin adlı hedefleri.
pub(super) struct Dests(HashMap<Vec<u8>, Object>);

impl Dests {
    pub fn read(doc: &Document) -> Self {
        let mut map = HashMap::new();
        if let Ok(cat) = doc.catalog() {
            if let Some(root) =
                get_dict(doc, cat, b"Names").and_then(|n| get_dict(doc, n, b"Dests"))
            {
                for (k, v) in tree_pairs(doc, root, b"Names") {
                    if let Ok(k) = k.as_str() {
                        map.entry(k.to_vec()).or_insert_with(|| v.clone());
                    }
                }
            }
            for (k, v) in get_dict(doc, cat, b"Dests").into_iter().flatten() {
                map.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        Dests(map)
    }
}

/// Sayfa → o sayfadaki adlı hedefler (ad ve sayfadaki yer).
pub(super) type Places = HashMap<usize, Vec<(Vec<u8>, Vec<Object>)>>;

pub(super) fn places(src: &Source) -> Places {
    let mut out = Places::new();
    for (name, o) in &src.dests.0 {
        if let Some((page, view)) = target(src, o) {
            out.entry(page).or_default().push((name.clone(), view));
        }
    }
    out
}

fn goal(page: ObjectId, view: Vec<Object>) -> Object {
    let mut a = vec![Object::Reference(page)];
    a.extend(view);
    if a.len() == 1 {
        a.push(Object::Name(b"Fit".to_vec()));
    }
    Object::Array(a)
}

/// Hedefin gösterdiği sayfanın kaynaktaki sırası ve sayfadaki yeri (`/XYZ …`).
fn target(src: &Source, o: &Object) -> Option<(usize, Vec<Object>)> {
    let doc = &src.doc;
    let mut o = deref(doc, o);
    // Ad → sözlük (`D`) → dizi: en çok birkaç adım.
    for _ in 0..4 {
        o = match o {
            Object::Array(a) => {
                let page = match a.first()? {
                    Object::Reference(id) => *src.order.get(id)?,
                    // Kurala aykırı ama yaygın: sayfanın sıra numarası.
                    Object::Integer(n) => {
                        usize::try_from(*n).ok().filter(|n| *n < src.pages.len())?
                    }
                    _ => return None,
                };
                let view = a[1..]
                    .iter()
                    .take(5)
                    .map(|v| match deref(doc, v) {
                        v @ (Object::Name(_) | Object::Integer(_) | Object::Real(_)) => v.clone(),
                        _ => Object::Null,
                    })
                    .collect();
                return Some((page, view));
            }
            Object::Dictionary(d) => get(doc, d, b"D")?,
            Object::Name(n) | Object::String(n, _) => deref(doc, src.dests.0.get(n)?),
            _ => return None,
        };
    }
    None
}

impl Part<'_> {
    /// Hedefin çıktıdaki hâli; gösterdiği sayfa alınmadıysa `None`.
    pub fn dest(&self, src: &Source, o: &Object) -> Option<Object> {
        let (page, view) = target(src, o)?;
        Some(goal(*self.kept.get(&page)?, view))
    }

    /// Alınan sayfalardaki adlı hedefler. Belgenin kendi bağlantıları sayfaya doğrudan bağlandı; bunlar
    /// dışarıdan verilen bağlantılar içindir (`rapor.pdf#bolum3`).
    pub fn places(&self, src: &Source) -> Option<Object> {
        let mut all: Vec<(&[u8], Object)> = Vec::new();
        for (page, id) in &self.kept {
            for (name, view) in src.places.get(page).into_iter().flatten() {
                all.push((name, goal(*id, view.clone())));
            }
        }
        if all.is_empty() {
            return None;
        }
        // Ad ağacı adların baytlarına göre sıralıdır.
        all.sort_unstable_by(|a, b| a.0.cmp(b.0));
        let list: Vec<Object> = all
            .into_iter()
            .flat_map(|(k, v)| [Object::String(k.to_vec(), StringFormat::Literal), v])
            .collect();
        let mut d = Dictionary::new();
        d.set("Names", Object::Array(list));
        Some(d.into())
    }

    /// Eylemin çıktıdaki hâli (nesne başvurusu değil, sözlüğün kendisi). Alınmayan sayfaya gitmekten
    /// başka işi kalmadıysa `None`.
    pub fn action(&mut self, src: &Source, o: &Object) -> Option<Object> {
        let mut budget = MAX_ACTIONS;
        self.chain(src, o, MAX_CHAIN, &mut budget)
    }

    fn chain(
        &mut self,
        src: &Source,
        o: &Object,
        depth: usize,
        budget: &mut usize,
    ) -> Option<Object> {
        let doc = &src.doc;
        let d = deref(doc, o).as_dict().ok()?;
        *budget = budget.checked_sub(1)?;
        let depth = depth.checked_sub(1)?;
        let next: Vec<&Object> = match (get(doc, d, b"Next"), d.get(b"Next")) {
            (Some(Object::Array(a)), _) => a.iter().collect(),
            (Some(_), Ok(one)) => vec![one],
            _ => vec![],
        };
        let mut next: Vec<Object> = next
            .into_iter()
            .filter_map(|n| self.chain(src, n, depth, budget))
            .collect();
        let own = match get_name(doc, d, b"S") {
            Some(b"GoTo") => d
                .get(b"D")
                .ok()
                .and_then(|t| self.dest(src, t))
                .map(|dest| {
                    let mut a = Dictionary::new();
                    a.set("S", "GoTo");
                    a.set("D", dest);
                    a
                }),
            // Makale akışları (`Threads`) taşınmaz.
            Some(b"Thread") | None => None,
            Some(b"JavaScript") if !self.script_is_safe(src, d) => {
                self.notes.insert(Note::FormScripts);
                None
            }
            Some(b"SubmitForm" | b"ResetForm") => self.field_action(src, d, b"Fields"),
            Some(b"Hide") => self.field_action(src, d, b"T"),
            Some(b"URI") if !self.solo => Some(self.web_action(src, d)),
            Some(_) => Some(self.cp.dict(src, d, &[b"Next"])),
        };
        let Some(mut own) = own else {
            // Kendisi düştüyse zincirin kalanı onun yerini alır.
            return (!next.is_empty()).then(|| next.remove(0));
        };
        match next.len() {
            0 => {}
            1 => own.set("Next", next.remove(0)),
            _ => own.set("Next", Object::Array(next)),
        }
        Some(Object::Dictionary(own))
    }

    /// Web adresi. Göreli adreslerin kökü (`URI` → `Base`) belgenin geneline yazılıdır, birleştirilen
    /// belgede taşınmaz: adres tamamlanır.
    fn web_action(&mut self, src: &Source, d: &Dictionary) -> Dictionary {
        let doc = &src.doc;
        let mut out = self.cp.dict(src, d, &[b"Next"]);
        let base = doc.catalog().ok().and_then(|c| get_dict(doc, c, b"URI"));
        let base = base.and_then(|u| get(doc, u, b"Base"));
        if let (Some(Object::String(base, _)), Some(Object::String(uri, f))) =
            (base, get(doc, d, b"URI"))
        {
            out.set("URI", Object::String(absolute(base, uri), *f));
        }
        out
    }

    /// Alanlara adıyla ya da başvurusuyla işaret eden eylem: alınmayan alanlar listeden çıkar, adı
    /// değişen alanın yeni adı yazılır. Hiç alan kalmadıysa `None`.
    fn field_action(&mut self, src: &Source, d: &Dictionary, key: &[u8]) -> Option<Dictionary> {
        let mut out = self.cp.dict(src, d, &[b"Next", key]);
        let Some(list) = get(&src.doc, d, key) else {
            return Some(out);
        };
        let one = |part: &Self, o: &Object| match o {
            Object::Reference(id) => part.cp.mapped(*id).map(Object::Reference),
            Object::String(..) => Some(part.renamed(o)),
            _ => None,
        };
        let v = match list {
            Object::Array(a) => {
                let kept: Vec<Object> = a.iter().filter_map(|o| one(self, o)).collect();
                (!kept.is_empty() || a.is_empty()).then_some(Object::Array(kept))
            }
            Object::String(..) => one(self, list),
            _ => d.get(key).ok().and_then(|o| one(self, o)),
        }?;
        out.set(key.to_vec(), v);
        Some(out)
    }

    /// Betik, adı değiştirilen bir alandan söz ediyorsa artık başka belgenin alanını okurdu.
    fn script_is_safe(&self, src: &Source, d: &Dictionary) -> bool {
        if self.renames.is_empty() {
            return true;
        }
        let text = match get(&src.doc, d, b"JS") {
            Some(o @ Object::String(..)) => decode_text_string(o).ok(),
            Some(Object::Stream(s)) => {
                // Yinelenen sayfada akışın içeriği, ilk kopyayla birlikte çıktıya alınmıştır.
                let taken = d.get(b"JS").and_then(Object::as_reference).ok();
                let taken = taken.and_then(|id| self.cp.mapped(id));
                let taken = taken.and_then(|id| self.cp.out.get_object(id).ok()?.as_stream().ok());
                let (doc, s) = taken.map_or((&src.doc, s), |s| (&*self.cp.out, s));
                super::resources::plain(doc, s)
                    .map(|b| Object::String(b, Default::default()))
                    .and_then(|o| decode_text_string(&o).ok())
            }
            _ => return true,
        };
        text.is_some_and(|t| {
            !self.renames.keys().any(|old| {
                ['"', '\''].iter().any(|q| {
                    t.contains(&format!("{q}{old}{q}")) || t.contains(&format!("{q}{old}."))
                })
            })
        })
    }

    /// Tetikleyici → eylem sözlüğü (`AA`).
    pub fn triggers(&mut self, src: &Source, o: &Object) -> Option<Object> {
        let d = deref(&src.doc, o).as_dict().ok()?;
        let out: Dictionary = d
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), self.action(src, v)?)))
            .collect();
        (!out.is_empty()).then_some(Object::Dictionary(out))
    }
}

/// Göreli adresin kökle tamamlanmış hâli (RFC 3986, 5.2); tam adres olduğu gibi kalır.
fn absolute(base: &[u8], uri: &[u8]) -> Vec<u8> {
    let scheme = |u: &[u8]| {
        let letter = |c: &u8| c.is_ascii_alphanumeric() || b"+-.".contains(c);
        let n = u.iter().position(|c| !letter(c))?;
        (n > 0 && u[n] == b':').then_some(n + 1)
    };
    let until = |from: usize, stops: &[u8]| {
        let n = base[from..].iter().position(|c| stops.contains(c));
        n.map_or(base.len(), |n| from + n)
    };
    let host = scheme(base).filter(|&s| base[s..].starts_with(b"//"));
    let (Some(host), None) = (host, scheme(uri)) else {
        return uri.to_vec();
    };
    let path = until(host + 2, b"/?#");
    let query = until(path, b"?#");
    let kept = match uri {
        [b'/', b'/', ..] => host,
        [b'/', ..] => path,
        [b'?', ..] => query,
        [] | [b'#', ..] => until(path, b"#"),
        _ => {
            let mut out = match base[path..query].iter().rposition(|&c| c == b'/') {
                Some(n) => base[..=path + n].to_vec(),
                None => [&base[..path], b"/"].concat(),
            };
            let mut rest = uri;
            loop {
                if let Some(r) = rest.strip_prefix(b"../") {
                    // Bir üst klasör; kökün üstüne çıkılmaz.
                    let up = out[path..out.len() - 1].iter().rposition(|&c| c == b'/');
                    out.truncate(path + up.unwrap_or(0) + 1);
                    rest = r;
                } else if let Some(r) = rest.strip_prefix(b"./") {
                    rest = r;
                } else {
                    return [&out, rest].concat();
                }
            }
        }
    };
    [&base[..kept], uri].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_addresses_are_completed_as_browsers_do() {
        // RFC 3986, 5.4 örnekleri.
        let base = "http://a/b/c/d;p?q";
        for (uri, want) in [
            ("g", "http://a/b/c/g"),
            ("./g/", "http://a/b/c/g/"),
            ("/g", "http://a/g"),
            ("//g", "http://g"),
            ("?y", "http://a/b/c/d;p?y"),
            ("g?y", "http://a/b/c/g?y"),
            ("#s", "http://a/b/c/d;p?q#s"),
            ("", "http://a/b/c/d;p?q"),
            ("../g", "http://a/b/g"),
            ("../../../g", "http://a/g"),
            ("g:h", "g:h"),
            ("https://x/y", "https://x/y"),
        ] {
            let got = absolute(base.as_bytes(), uri.as_bytes());
            assert_eq!(String::from_utf8(got).unwrap(), want, "{uri}");
        }
        let odd = |base: &str| String::from_utf8(absolute(base.as_bytes(), b"g")).unwrap();
        assert_eq!(odd("http://a"), "http://a/g");
        assert_eq!(odd("http://a?q=/x/"), "http://a/g");
        assert_eq!(odd("belge/kok"), "g");
        assert_eq!(odd(""), "g");
    }
}
