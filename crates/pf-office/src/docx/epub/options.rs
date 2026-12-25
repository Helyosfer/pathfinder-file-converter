//! E-kitabın ayarları ve ayar penceresine belgeden önerilenler.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Kitap nerelerden bölünür?
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum ChapterLayout {
    /// En üst düzey başlıklar; belgede başlık biçimi hiç yoksa "Bölüm 3" gibi satırlar. Sayfa sonu
    /// yeni sayfa açar ama bölüm sayılmaz.
    #[default]
    Auto,
    /// Yalnız en üst düzey başlıklar; aradaki sayfa sonları yeni sayfa açmaz.
    TopHeading,
    /// Her düzeyden başlık ve biçim verilmemiş "Bölüm 3" gibi satırlar.
    EveryHeading,
    /// Word'de elle yeni sayfaya geçilen her yer.
    PageBreaks,
    /// Bölünmez.
    Single,
}

/// Boş bırakılanı belge belirler. Hepsi boşken (tek tık) çıkan kitap, [`EbookPreview`]daki ad ve dille
/// çıkanla aynıdır; yalnız yazar kendiliğinden yazılmaz.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EbookOptions {
    /// Yoksa belgede görünen başlık, belge bilgilerindeki ad ya da dosya adı.
    pub title: Option<String>,
    /// Yoksa kitaba yazar yazılmaz: Word yazarı bilgisayarın kullanıcı adından alır.
    pub author: Option<String>,
    /// Dil kodu ("tr", "en-US"). Yoksa yazının kendisinden anlaşılan ya da belgede yazan dil.
    pub language: Option<String>,
    /// JPEG ya da PNG. Yoksa belgenin başındaki resim kapak olur.
    pub cover: Option<Vec<u8>>,
    pub chapters: ChapterLayout,
}

/// Ayar penceresinin ilk hâli.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EbookPreview {
    pub title: String,
    /// Belge bilgilerindeki yazar; programların yazdığı adlar ("Windows User") önerilmez.
    pub author: Option<String>,
    /// Bilinmiyorsa "und".
    pub language: String,
    /// Belgenin başında resim var: kapak seçilmezse kapak odur.
    pub own_cover: bool,
    /// O resim (motorun okuduğu hâliyle; EMF ve WMF, SVG olarak gelir).
    pub cover: Option<Vec<u8>>,
    /// Her bölme biçiminde bulunan bölümler.
    pub chapters: BTreeMap<ChapterLayout, ChapterList>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterList {
    /// Bütün bölümlerin sayısı; 0 ise kitap tek parçadır.
    pub count: usize,
    /// Baştan en çok [`ChapterList::SHOWN`] tanesi.
    pub items: Vec<Chapter>,
}

impl ChapterList {
    pub const SHOWN: usize = 500;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    /// Başlığın düzeyi, 0'dan.
    pub level: usize,
}

/// Tek satıra indirir; boşsa `None`. Aşırı uzunu ve denetim karakterlerini keser.
pub(super) fn line(t: &str, max: usize) -> Option<String> {
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = t.chars().filter(|c| !c.is_control()).take(max).collect();
    let t = t.trim();
    (!blank(t)).then(|| t.to_owned())
}

/// Yazıda görünen bir şey yok. Siteden yapıştırılan boş satırlar sıfır genişlikli karakter taşıyabilir.
pub(super) fn blank(t: &str) -> bool {
    t.chars()
        .all(|c| c.is_whitespace() || c.is_control() || unseen(c))
}

/// Sıfır genişlikli boşluklar, yön işaretleri, yumuşak tire, boş harfler.
pub(super) fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
        | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}')
}

/// Dil kodunun kitaba yazılabilecek hâli: dil, yazı türü, bölge ve değişke, kuralın istediği sırayla
/// (Word 2003 "az-AZ-Latn" yazardı). Tanınmayan parça ve tek harften sonrası atılır.
pub(super) fn language_code(t: &str) -> Option<String> {
    let letters = |p: &str| p.bytes().all(|b| b.is_ascii_alphabetic());
    let mut parts = t.trim().split('-');
    let first = parts.next()?;
    if !matches!(first.len(), 2 | 3) || !letters(first) {
        return None;
    }
    let mut rest = [None; 3];
    for p in parts.take_while(|p| p.len() != 1) {
        let at = match p.len() {
            4 if letters(p) => 0,
            2 if letters(p) => 1,
            3 if p.bytes().all(|b| b.is_ascii_digit()) => 1,
            5..=8 if p.bytes().all(|b| b.is_ascii_alphanumeric()) => 2,
            _ => continue,
        };
        rest[at].get_or_insert(p);
    }
    let code = first.to_lowercase();
    Some(rest.iter().flatten().fold(code, |c, p| c + "-" + p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_becomes_one_clean_line() {
        assert_eq!(
            line("  Kayıp \n\t Şehir\u{7} ", 80).as_deref(),
            Some("Kayıp Şehir")
        );
        assert_eq!(line(" \u{1} \n", 80), None);
        assert_eq!(line("ışıklar", 3).as_deref(), Some("ışı"));
    }

    #[test]
    fn only_language_codes_pass() {
        for ok in [
            "tr",
            "tr-TR",
            " en-US ",
            "zh-Hant-TW",
            "es-419",
            "ca-ES-valencia",
            "ckb",
            "und",
        ] {
            assert_eq!(language_code(ok).as_deref(), Some(ok.trim()));
        }
        // Kurala uymayan parça atılır, sırası yanlış olan yerine konur.
        for (odd, want) in [
            ("tr-", "tr"),
            ("TR-tr", "tr-tr"),
            ("uz-UZ-Cyrl", "uz-Cyrl-UZ"),
            ("tr-TR-TR", "tr-TR"),
            ("en-12-US", "en-US"),
            ("zh-CHS", "zh"),
            ("en-x-GB", "en"),
            ("tr-TR-abcdefghijklmnop", "tr-TR"),
        ] {
            assert_eq!(language_code(odd).as_deref(), Some(want), "{odd}");
        }
        for bad in ["", "t", "türkçe", "tr\"/>", "tr TR", "english", "x-none"] {
            assert_eq!(language_code(bad), None, "{bad}");
        }
    }
}
