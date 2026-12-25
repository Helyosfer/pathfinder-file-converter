//! Kitaba belgeden çıkarılanlar: ayar penceresi bunları önerir, tek tık doğrudan kullanır. Bölüm
//! listesi, kitabı yazan kodun kendisiyle çıkarılır: pencerede görünen liste kitabın içindekiler
//! listesidir.

use std::collections::BTreeMap;

use super::language::{detect, fold};
use super::options::{line, Chapter, ChapterLayout, ChapterList, EbookPreview};
use super::{plain, read, walk, Pictures, Source};
use crate::package::Package;
use crate::xml::{parse, NodeExt};
use crate::OfficeError;

/// Listede gösterilen adın en çok harfi.
const NAME: usize = 200;

pub(crate) fn preview(data: &[u8], name: &str) -> Result<EbookPreview, OfficeError> {
    read(data, |src| {
        let mut chapters = BTreeMap::from([(ChapterLayout::Single, ChapterList::default())]);
        let mut pictures = Pictures::for_window();
        let (mut seen, mut cover) = (None, None);
        for layout in [
            ChapterLayout::Auto,
            ChapterLayout::TopHeading,
            ChapterLayout::EveryHeading,
            ChapterLayout::PageBreaks,
        ] {
            let mut b = walk(src, layout, pictures)?;
            let list: Vec<_> = b.contents().into_iter().filter(|e| e.chapter).collect();
            let items = list.iter().take(ChapterList::SHOWN).map(|e| Chapter {
                title: line(&e.text, NAME).unwrap_or_default(),
                level: e.level,
            });
            chapters.insert(
                layout,
                ChapterList {
                    count: list.len(),
                    items: items.collect(),
                },
            );
            if layout == ChapterLayout::Auto {
                seen = b.title.take();
                cover = b.cover.take();
            }
            pictures = b.pictures;
        }
        Ok(EbookPreview {
            title: title(src, seen, name),
            author: properties(src.pkg).1,
            language: language(src),
            own_cover: cover.is_some(),
            cover: cover.and_then(|n| Some(pictures.images.get(&n)?.to_vec())),
            chapters,
        })
    })
}

/// Kitabın adı: belgede görünen başlık (`seen`), yoksa belge bilgilerindeki ad, o da yoksa dosyanınki.
pub(super) fn title(src: &Source, seen: Option<String>, name: &str) -> String {
    seen.and_then(|t| line(&t, NAME))
        .or_else(|| properties(src.pkg).0)
        .unwrap_or_else(|| match name.trim() {
            "" => "—".into(),
            t => t.to_owned(),
        })
}

/// Kitabın dili: yazının kendisinden okunur; anlaşılmıyorsa belgede yazan, o da yoksa `und`.
pub(super) fn language(src: &Source) -> String {
    let texts: Vec<String> = src.nodes.iter().map(|n| plain(*n)).collect();
    detect(
        &super::language(src.styles).unwrap_or("und".into()),
        texts.iter().map(String::as_str),
    )
}

/// Belge bilgilerindeki ad ve yazar (`docProps/core.xml`). Bozuksa yok sayılır.
fn properties(pkg: &Package) -> (Option<String>, Option<String>) {
    let read = || {
        let rels = pkg.rels("").ok()?;
        let part = rels.values().find(|r| r.kind == "core-properties")?;
        let text = pkg.text(&part.target).ok()??;
        let doc = parse(&text).ok()?;
        let get = |k: &str| Some(doc.root_element().kid(k)?.text()?.to_owned());
        Some((get("title"), get("creator")))
    };
    let (title, creator) = read().unwrap_or_default();
    let title = title.and_then(|t| line(name_only(&t), NAME));
    // Word birden çok yazarı noktalı virgülle ayırır.
    let people: Vec<String> = creator
        .iter()
        .flat_map(|c| c.split(';'))
        .filter_map(|p| line(p, NAME))
        .filter(|p| !automatic(p))
        .collect();
    (
        title.filter(|t| !automatic(t)),
        line(&people.join(", "), NAME),
    )
}

/// Eski yazdırma programları adın önüne kendi adlarını, arkasına uzantıyı, bazen dosyanın bütün yolunu
/// yazar. Kişinin klasör adları kitabın adına girmesin.
fn name_only(t: &str) -> &str {
    let t = t.trim().trim_start_matches("Microsoft Word - ");
    let path = t.contains(":\\") || t.starts_with("\\\\");
    let t = if path {
        t.rsplit('\\').next().unwrap_or("")
    } else {
        t
    };
    match t.rsplit_once('.') {
        Some((name, "doc" | "docx" | "rtf" | "odt" | "DOC" | "DOCX" | "RTF" | "ODT")) => name,
        _ => t,
    }
}

/// Kişinin yazmadığı ad: programın ya da bilgisayarın koyduğu.
fn automatic(t: &str) -> bool {
    matches!(
        fold(t).as_str(),
        "python-docx"
            | "apache poi"
            | "docx4j"
            | "microsoft office user"
            | "microsoft office kullanicisi"
            | "windows user"
            | "windows kullanicisi"
            | "user"
            | "kullanici"
            | "admin"
            | "administrator"
            | "yönetici"
            | "owner"
            | "author"
            | "yazar"
            | "unknown"
            | "bilinmiyor"
            | "pc"
            | "hp"
            | "asus"
            | "acer"
            | "lenovo"
            | "casper"
            | "monster"
            | "toshiba"
            | "word document"
            | "word belgesi"
            | "document"
            | "document1"
            | "belge"
            | "belge1"
            | "untitled"
            | "adsiz"
            | "başliksiz"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_written_by_programs_are_not_suggested() {
        for t in [
            "python-docx",
            "Windows Kullanıcısı",
            "Microsoft Office User",
            "HP",
            "Belge1",
        ] {
            assert!(automatic(t), "{t}");
        }
        for t in [
            "Çağla Yılmaz",
            "Admin Demir",
            "Kayıp Şehir",
            "Yazarın Defteri",
        ] {
            assert!(!automatic(t), "{t}");
        }
    }
}
