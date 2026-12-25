//! E-kitabın sıkı denetimi: `epubcheck`in baktığı kuralların burada karşılığı olanlar. Testler ve
//! bulanık deneme (`examples/bulanik.rs`) kullanır. İlk kural ihlalinde nedeniyle durur.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

use roxmltree::{Document, Node, ParsingOptions};
use zip::CompressionMethod;

/// Denetimden geçen kitabın künyesi.
#[derive(Debug, Default)]
#[allow(dead_code)]
pub struct Book {
    pub title: String,
    pub author: Option<String>,
    pub language: String,
    /// Kapak resminin yolu ve türü.
    pub cover: Option<(String, String)>,
    /// İçindekiler: derinlik (0'dan) ve ad.
    pub toc: Vec<(usize, String)>,
    /// Okuma sırasındaki sayfalar.
    pub pages: Vec<String>,
    pub files: HashMap<String, Vec<u8>>,
}

const INLINE: &[&str] = &[
    "a", "em", "strong", "u", "s", "sup", "sub", "span", "br", "img", "ruby", "rt",
];

fn text<'d>(n: Node<'d, '_>, name: &str) -> Vec<&'d str> {
    n.descendants()
        .filter(|c| c.tag_name().name() == name)
        .map(|c| c.text().unwrap_or(""))
        .collect()
}

fn attr<'d>(n: Node<'d, '_>, name: &str) -> &'d str {
    n.attributes()
        .find(|a| a.name() == name)
        .map_or("", |a| a.value())
}

/// Dil kodu kurala uyuyor mu: dil, yazı, bölge ve değişke; bu sırayla, her biri en çok bir kez.
fn well_formed(tag: &str) -> bool {
    let mut last = 0;
    tag.split('-').all(|p| {
        let letters = p.bytes().all(|b| b.is_ascii_alphabetic());
        let digits = p.bytes().all(|b| b.is_ascii_digit());
        let at = match p.len() {
            2 | 3 if last == 0 && letters => 1,
            _ if last == 0 => return false,
            4 if letters => 2,
            2 if letters => 3,
            3 if digits => 3,
            5..=8 if p.bytes().all(|b| b.is_ascii_alphanumeric()) => 4,
            _ => return false,
        };
        std::mem::replace(&mut last, at) < at
    })
}

/// Web ya da e-posta adresi `epubcheck`in kabul ettiği gibi mi?
fn valid_address(to: &str) -> bool {
    if to.contains(|c: char| c.is_whitespace() || "\"<>\\^`{|}".contains(c)) {
        return false;
    }
    let Some((_, rest)) = to.split_once("://") else {
        return to.len() > "mailto:".len();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    if let Some(v6) = host.strip_prefix('[') {
        return v6.contains(']');
    }
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    let name = name.strip_suffix('.').unwrap_or(name);
    port.parse::<u16>().is_ok()
        && name
            .split('.')
            .all(|l| (1..64).contains(&l.chars().count()))
}

fn all_text(n: Node) -> String {
    n.descendants()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect()
}

pub fn check(epub: &[u8]) -> Result<Book, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(epub)).map_err(|e| e.to_string())?;
    let mut files = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().map_err(|e| e.to_string())?.to_string();
        let mut b = vec![];
        f.read_to_end(&mut b).map_err(|e| e.to_string())?;
        if i == 0 && (name != "mimetype" || f.compression() != CompressionMethod::Stored) {
            return Err("ilk dosya sıkıştırılmamış mimetype değil".into());
        }
        if files.insert(name.clone(), b).is_some() {
            return Err(format!("{name} iki kez"));
        }
    }
    if files["mimetype"] != b"application/epub+zip" {
        return Err("mimetype yanlış".into());
    }
    // Bütün metin dosyaları iyi biçimli XML olmalı.
    let read = |n: &str| -> Result<&str, String> {
        let b = files.get(n).ok_or(format!("{n} yok"))?;
        std::str::from_utf8(b).map_err(|e| format!("{n}: {e}"))
    };
    fn parse<'t>(n: &str, t: &'t str) -> Result<Document<'t>, String> {
        let opts = ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        Document::parse_with_options(t, opts).map_err(|e| format!("{n}: {e}"))
    }
    let container = parse("container", read("META-INF/container.xml")?)?;
    let root = container
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")
        .map(|n| attr(n, "full-path"))
        .ok_or("rootfile yok")?;
    if root != "OEBPS/content.opf" {
        return Err(format!("beklenmeyen kök {root}"));
    }

    // --- künye
    let opf = parse("opf", read(root)?)?;
    let opf = opf.root_element();
    let one = |name: &str| -> Result<String, String> {
        match text(opf, name).as_slice() {
            [t] if !t.trim().is_empty() => Ok((*t).to_owned()),
            l => Err(format!("{name}: {} tane ya da boş", l.len())),
        }
    };
    let (id, title, language) = (one("identifier")?, one("title")?, one("language")?);
    if !opf.descendants().any(|n| {
        n.tag_name().name() == "identifier" && attr(n, "id") == attr(opf, "unique-identifier")
    }) {
        return Err("unique-identifier karşılıksız".into());
    }
    if !well_formed(&language) {
        return Err(format!("dil kodu {language}"));
    }
    let creators = text(opf, "creator");
    if creators.len() > 1 || creators.iter().any(|c| c.trim().is_empty()) {
        return Err("yazar boş ya da birden çok".into());
    }
    let metas: Vec<Node> = opf
        .descendants()
        .filter(|n| n.tag_name().name() == "meta")
        .collect();
    let stamp = metas
        .iter()
        .filter(|n| attr(**n, "property") == "dcterms:modified")
        .filter_map(|n| n.text())
        .collect::<Vec<_>>();
    if stamp.len() != 1 || stamp[0].len() != 20 || !stamp[0].ends_with('Z') {
        return Err(format!("dcterms:modified: {stamp:?}"));
    }

    // --- içerik listesi
    let mut items: HashMap<&str, Node> = HashMap::new();
    let mut listed = HashSet::new();
    let mut covers = vec![];
    let mut navs = vec![];
    for n in opf.descendants().filter(|n| n.tag_name().name() == "item") {
        let href = attr(n, "href");
        let want = match href.rsplit('.').next().unwrap_or("") {
            "xhtml" => "application/xhtml+xml",
            "ncx" => "application/x-dtbncx+xml",
            "css" => "text/css",
            "jpg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "svg" => "image/svg+xml",
            e => return Err(format!("bilinmeyen uzantı {e}")),
        };
        if attr(n, "media-type") != want {
            return Err(format!("{href}: tür {}", attr(n, "media-type")));
        }
        if !files.contains_key(&format!("OEBPS/{href}")) {
            return Err(format!("{href} listede var, kitapta yok"));
        }
        if !listed.insert(href) || items.insert(attr(n, "id"), n).is_some() {
            return Err(format!("{href} ya da kimliği iki kez"));
        }
        match attr(n, "properties") {
            "cover-image" => covers.push(n),
            "nav" => navs.push(href),
            "" => {}
            p => return Err(format!("{href}: {p}")),
        }
    }
    for f in files.keys() {
        let known = f == "mimetype"
            || f == "META-INF/container.xml"
            || f == root
            || f.strip_prefix("OEBPS/").is_some_and(|h| listed.contains(h));
        if !known {
            return Err(format!("{f} listede yok"));
        }
    }
    let [nav_name] = navs.as_slice() else {
        return Err("gezinme dosyası bir tane değil".into());
    };
    let cover = match covers.as_slice() {
        [] => None,
        [c] => Some((
            attr(*c, "href").to_owned(),
            attr(*c, "media-type").to_owned(),
        )),
        _ => return Err("birden çok kapak".into()),
    };
    // EPUB 2 kapak bildirimi aynı resmi göstermeli.
    for m in metas.iter().filter(|m| attr(**m, "name") == "cover") {
        let to = items
            .get(attr(*m, "content"))
            .ok_or("kapak bildirimi karşılıksız")?;
        if cover.as_ref().map(|c| c.0.as_str()) != Some(attr(*to, "href")) {
            return Err("iki kapak bildirimi ayrı resimleri gösteriyor".into());
        }
    }
    let spine = opf
        .descendants()
        .find(|n| n.tag_name().name() == "spine")
        .ok_or("spine yok")?;
    let ncx_name = items
        .get(attr(spine, "toc"))
        .map(|n| attr(*n, "href"))
        .ok_or("spine toc karşılıksız")?;
    let mut pages: Vec<String> = vec![];
    for r in spine.children().filter(Node::is_element) {
        let href = items
            .get(attr(r, "idref"))
            .map(|n| attr(*n, "href"))
            .ok_or("spine karşılıksız")?;
        if !href.ends_with(".xhtml") || pages.iter().any(|p| p == href) {
            return Err(format!("spine: {href}"));
        }
        pages.push(href.to_owned());
    }
    if pages.is_empty() {
        return Err("okunacak sayfa yok".into());
    }

    // --- sayfalar: önce bütün kimlikler, sonra bağlantılar
    let texts: Vec<(&str, &str)> = listed
        .iter()
        .filter(|h| h.ends_with(".xhtml"))
        .map(|h| Ok((*h, read(&format!("OEBPS/{h}"))?)))
        .collect::<Result<_, String>>()?;
    let docs: Vec<(&str, Document)> = texts
        .iter()
        .map(|(h, t)| Ok((*h, parse(h, t)?)))
        .collect::<Result<_, String>>()?;
    let mut ids: HashSet<(&str, &str)> = HashSet::new();
    for (h, d) in &docs {
        for n in d.descendants().filter(|n| n.has_attribute("id")) {
            if !ids.insert((h, attr(n, "id"))) {
                return Err(format!("{h}: {} kimliği iki kez", attr(n, "id")));
            }
        }
    }
    let target = |from: &str, link: &str| -> Result<(), String> {
        let (file, id) = link.split_once('#').unwrap_or((link, ""));
        let file = if file.is_empty() { from } else { file };
        if !listed.contains(file) {
            return Err(format!("{from}: {link} yok"));
        }
        if link.contains('#') && !ids.contains(&(file, id)) {
            return Err(format!("{from}: {link} hedefi yok"));
        }
        Ok(())
    };
    for (h, d) in &docs {
        let html = d.root_element();
        if html.tag_name().name() != "html" || attr(html, "lang") != language {
            return Err(format!("{h}: kök öğe ya da dil"));
        }
        if text(html, "title").iter().all(|t| t.trim().is_empty()) {
            return Err(format!("{h}: adsız"));
        }
        for n in d.descendants().filter(Node::is_element) {
            let tag = n.tag_name().name();
            match tag {
                "img" => {
                    target(h, attr(n, "src"))?;
                    if !n.has_attribute("alt") {
                        return Err(format!("{h}: açıklamasız resim"));
                    }
                }
                "a" if n.has_attribute("href") => {
                    let to = attr(n, "href");
                    if !(to.starts_with("http:")
                        || to.starts_with("https:")
                        || to.starts_with("mailto:"))
                    {
                        target(h, to)?;
                    } else if !valid_address(to) {
                        return Err(format!("{h}: adres geçersiz"));
                    }
                }
                _ => {}
            }
            // Satır içi öğelerin ve paragrafların içinde blok olmaz.
            let holds_text = INLINE.contains(&tag)
                || tag == "p"
                || tag.starts_with('h') && tag.len() == 2 && tag != "hr";
            if holds_text {
                if let Some(c) = n
                    .children()
                    .find(|c| c.is_element() && !INLINE.contains(&c.tag_name().name()))
                {
                    return Err(format!("{h}: <{tag}> içinde <{}>", c.tag_name().name()));
                }
            }
            if matches!(tag, "table" | "tr" | "ol") && !n.children().any(|c| c.is_element()) {
                return Err(format!("{h}: boş <{tag}>"));
            }
            let inside: Option<&[&str]> = match tag {
                "table" => Some(&["colgroup", "tr"]),
                "colgroup" => Some(&["col"]),
                "tr" => Some(&["td", "th"]),
                "ol" => Some(&["li"]),
                _ => None,
            };
            let odd = n
                .children()
                .filter(Node::is_element)
                .map(|c| c.tag_name().name())
                .find(|c| inside.is_some_and(|i| !i.contains(c)));
            if let Some(c) = odd {
                return Err(format!("{h}: <{tag}> içinde <{c}>"));
            }
            if tag == "a" && n.ancestors().skip(1).any(|p| p.tag_name().name() == "a") {
                return Err(format!("{h}: bağlantı içinde bağlantı"));
            }
        }
    }

    // --- içindekiler
    let nav = &docs.iter().find(|d| d.0 == *nav_name).ok_or("nav yok")?.1;
    let toc_root = nav
        .descendants()
        .find(|n| n.tag_name().name() == "nav" && attr(*n, "type") == "toc")
        .ok_or("toc yok")?;
    let mut toc = vec![];
    let mut last = (0, 0);
    for a in toc_root
        .descendants()
        .filter(|n| n.tag_name().name() == "a")
    {
        let depth = a
            .ancestors()
            .filter(|n| n.tag_name().name() == "ol")
            .count();
        let name = all_text(a);
        if name.trim().is_empty() {
            return Err("içindekilerde adsız satır".into());
        }
        // Okuma sırasına uymalı.
        let link = attr(a, "href");
        let (file, id) = link.split_once('#').unwrap_or((link, ""));
        let page = pages.iter().position(|p| p == file).ok_or(format!(
            "içindekiler okuma sırasında olmayan {file} gösteriyor"
        ))?;
        let doc = &docs.iter().find(|d| d.0 == file).ok_or("sayfa yok")?.1;
        let at = doc
            .descendants()
            .position(|n| !id.is_empty() && attr(n, "id") == id)
            .unwrap_or(0);
        if (page, at) < last {
            return Err(format!("içindekiler sırasız: {name}"));
        }
        last = (page, at);
        toc.push((depth - 1, name));
    }
    let ncx = parse("ncx", read(&format!("OEBPS/{ncx_name}"))?)?;
    let points: Vec<Node> = ncx
        .descendants()
        .filter(|n| n.tag_name().name() == "navPoint")
        .collect();
    let names: Vec<String> = points
        .iter()
        .map(|p| all_text(p.first_element_child().unwrap()).trim().to_owned())
        .collect();
    if names.iter().ne(toc
        .iter()
        .map(|t| t.1.trim().to_owned())
        .collect::<Vec<_>>()
        .iter())
    {
        return Err("iki içindekiler listesi ayrı".into());
    }
    for (i, p) in points.iter().enumerate() {
        if attr(*p, "playOrder") != (i + 1).to_string() {
            return Err("playOrder sırasız".into());
        }
        let c = p
            .children()
            .find(|c| c.tag_name().name() == "content")
            .ok_or("navPoint hedefsiz")?;
        target("ncx", attr(c, "src"))?;
    }
    if !ncx
        .descendants()
        .any(|n| attr(n, "name") == "dtb:uid" && attr(n, "content") == id)
    {
        return Err("ncx kimliği kitabınkinden ayrı".into());
    }
    for r in opf
        .descendants()
        .filter(|n| n.tag_name().name() == "reference")
    {
        target("guide", attr(r, "href"))?;
    }
    let author = creators.first().map(|c| (*c).to_owned());
    drop(docs);
    Ok(Book {
        title,
        author,
        language,
        cover,
        toc,
        pages,
        files: files.clone(),
    })
}
