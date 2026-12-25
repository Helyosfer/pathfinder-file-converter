//! OpenDocument (ODT, ODS). Metin belgesi bellekte DOCX paketine çevrilir, dizgiyi Word motoru
//! yapar: Word için sınanmış her kural burada da geçerlidir. LibreOffice'in farklı kuralları pakete
//! yazılan özel ayarlarla (`pf…`) bildirilir; Office dosyalarında bunlar bulunmaz. Hesap tablosunun
//! sayfaları doğrudan çizilir ([`sheet`]).

mod chart;
mod math;
mod number;
mod pack;
mod picture;
#[cfg(test)]
pub(crate) mod seen;
mod shape;
pub(crate) mod sheet;
mod style;
pub(crate) mod text;

use std::borrow::Cow;

use roxmltree::Node;

use crate::package::{decode_text, Package};
use crate::warning::Warning;
use crate::xml::{real, NodeExt};
use crate::OfficeError;

/// İç içe öğe sınırı (liste, bölüm, tablo, kutu).
const MAX_DEPTH: usize = 40;

pub(crate) struct Converted {
    /// Çevrilmiş paket.
    pub data: Vec<u8>,
    pub warnings: Vec<Warning>,
}

/// ODF belgesinin okunmuş bölümleri. Düz XML (`.fodt`, `.fods`) belgede hepsi aynı metindedir.
pub(crate) struct Source<'a> {
    pkg: Option<Package<'a>>,
    pub content: String,
    pub styles: Option<String>,
    pub settings: Option<String>,
    pub meta: Option<String>,
}

impl<'a> Source<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, OfficeError> {
        if !data.starts_with(b"PK") {
            let mut content = decode_text(data.to_vec())?;
            if !content.contains("office:document") {
                return Err(OfficeError::Decode);
            }
            blank_doctype(&mut content);
            declare_prefixes(&mut content);
            return Ok(Source {
                pkg: None,
                content,
                styles: None,
                settings: None,
                meta: None,
            });
        }
        let pkg = Package::open(data)?;
        if locked(&pkg)? {
            return Err(OfficeError::Encrypted);
        }
        let part = |name: &str| -> Result<Option<String>, OfficeError> {
            Ok(pkg.text(name)?.map(|mut t| {
                blank_doctype(&mut t);
                declare_prefixes(&mut t);
                t
            }))
        };
        Ok(Source {
            content: part("content.xml")?.ok_or(OfficeError::Decode)?,
            styles: part("styles.xml")?,
            settings: part("settings.xml")?,
            meta: part("meta.xml")?,
            pkg: Some(pkg),
        })
    }
}

/// Belgenin içindeki öteki dosyalar: resimler ve gömülü nesneler.
pub(crate) trait Files {
    /// Paketteki dosya; dışarıya giden adresler için `None`.
    fn read(&self, href: &str) -> Result<Option<Vec<u8>>, OfficeError>;
    /// Gömülü nesnenin (`./Object 1`) bir bölümü.
    fn object(&self, href: &str, part: &str) -> Result<Option<String>, OfficeError>;
}

impl Files for Source<'_> {
    fn read(&self, href: &str) -> Result<Option<Vec<u8>>, OfficeError> {
        match (&self.pkg, inside(href)) {
            (Some(p), Some(n)) => p.read(&n),
            _ => Ok(None),
        }
    }

    fn object(&self, href: &str, part: &str) -> Result<Option<String>, OfficeError> {
        let (Some(p), Some(n)) = (&self.pkg, inside(href)) else {
            return Ok(None);
        };
        Ok(p.text(&format!("{n}/{part}"))?.map(|mut t| {
            blank_doctype(&mut t);
            declare_prefixes(&mut t);
            t
        }))
    }
}

/// Belge parolalı mı? Yalnız bildirime bakar; ağır çeviriye girmeden sorulabilir.
pub(crate) fn encrypted(data: &[u8]) -> bool {
    data.starts_with(b"PK")
        && Package::open(data)
            .and_then(|p| locked(&p))
            .unwrap_or(false)
}

fn locked(pkg: &Package) -> Result<bool, OfficeError> {
    // ODF 1.4 bütün paketi tek bir şifreli bölüme koyar.
    if pkg.has_prefix("encrypted-package") {
        return Ok(true);
    }
    // Bildirim her zaman UTF-8 değildir; okunamıyorsa şifreli sayılmaz.
    let list = pkg.read("META-INF/manifest.xml")?.unwrap_or_default();
    let list = String::from_utf8_lossy(&list);
    // Parolalı bir makro kitaplığı belgenin açılmasına engel değildir.
    Ok(list.split("file-entry").any(|e| {
        e.contains("encryption-data")
            && ["content.xml", "styles.xml"]
                .iter()
                .any(|n| e.contains(&format!("\"{n}\"")) || e.contains(&format!("'{n}'")))
    }))
}

/// Paket içi yol. Dış adres (`http://…`, `../resim.png`) için `None`.
fn inside(href: &str) -> Option<String> {
    let h = href.trim();
    let h = h.strip_prefix("./").unwrap_or(h);
    let outside = h.is_empty() || h.starts_with(['/', '#', '.']) || h.contains(':');
    (!outside).then(|| h.trim_end_matches('/').to_owned())
}

/// Eski belgelerin başındaki DTD bildirimi okunmadan boşaltılır; varlık tanımı taşıyan bırakılır
/// ve ayrıştırıcıda reddedilir.
fn blank_doctype(t: &mut String) {
    let head: String = t.chars().take(2000).collect();
    let Some(at) = head.find("<!DOCTYPE") else {
        return;
    };
    let Some(n) = t[at..].find('>') else { return };
    if !t[at..at + n].contains('[') {
        t.replace_range(at..=at + n, "");
    }
}

/// Bildirilmeden kullanılmış ad alanı önekleri kök öğede bildirilir. LibreOffice böyle belgeyi açar;
/// ayrıştırıcı ise bütün belgeyi reddederdi.
fn declare_prefixes(t: &mut String) {
    let b = t.as_bytes();
    let mut known: Vec<&[u8]> = vec![b"xml", b"xmlns"];
    let mut used: Vec<&[u8]> = vec![];
    let mut root = None;
    let mut i = 0;
    while let Some(at) = b[i..].iter().position(|c| *c == b'<').map(|n| i + n + 1) {
        let skip = |end: &[u8]| {
            let n = b[at..].windows(end.len()).position(|w| w == end);
            n.map_or(b.len(), |n| at + n + end.len())
        };
        i = match b.get(at..).unwrap_or_default() {
            [b'!', b'-', b'-', ..] => skip(b"-->"),
            [b'!', b'[', ..] => skip(b"]]>"),
            [b'?', ..] => skip(b"?>"),
            _ => at,
        };
        if i != at || matches!(b.get(at), None | Some(b'/' | b'!')) {
            i = i.max(at);
            continue;
        }
        // Etiketin adı ve özniteliklerinin adları; değerler geçilir.
        let mut from = at;
        while from < b.len() && b[from] != b'>' {
            let n = b[from..].iter().position(|c| {
                matches!(c, b'=' | b'>' | b'/' | b'"' | b'\'') || c.is_ascii_whitespace()
            });
            let end = n.map_or(b.len(), |n| from + n);
            let name = &b[from..end];
            if from == at && root.is_none() {
                root = Some(end);
            }
            if let Some(n) = name.iter().position(|c| *c == b':') {
                let (prefix, rest) = (&name[..n], &name[n + 1..]);
                if prefix == b"xmlns" {
                    known.push(rest);
                } else if !known.contains(&prefix) && !used.contains(&prefix) && used.len() < 100 {
                    used.push(prefix);
                }
            }
            from = end;
            match b.get(from) {
                Some(q @ (b'"' | b'\'')) => {
                    let n = b[from + 1..].iter().position(|c| c == q);
                    from = n.map_or(b.len(), |n| from + n + 2);
                }
                Some(b'>') | None => {}
                _ => from += 1,
            }
        }
        i = from;
    }
    let missing: String = used
        .iter()
        .filter(|p| !known.contains(p))
        .filter_map(|p| std::str::from_utf8(p).ok())
        .filter(|p| p.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)))
        .map(|p| format!(" xmlns:{p}=\"urn:{p}\""))
        .collect();
    if let Some(root) = root.filter(|_| !missing.is_empty()) {
        t.insert_str(root, &missing);
    }
}

/// ODF uzunluğu → punto. LibreOffice gibi önce milimetrenin yüzde birine, sonra twip'e yuvarlanır;
/// satırlar sayfalara ancak böyle onunki gibi bölünür.
pub(crate) fn len(v: &str) -> Option<f64> {
    let v = v.trim();
    for (unit, k) in [
        ("cm", 72.0 / 2.54),
        ("mm", 7.2 / 2.54),
        ("pt", 1.0),
        ("inch", 72.0),
        ("in", 72.0),
        ("pc", 12.0),
        ("px", 0.75),
    ] {
        if let Some(n) = v.strip_suffix(unit) {
            let hundredths = (real(n)? * k * 2540.0 / 72.0).round();
            let twips = (hundredths * 1440.0 / 2540.0).round();
            return Some((twips / 20.0).clamp(-20_000.0, 20_000.0));
        }
    }
    // Birimsiz sıfır da yazılır.
    real(v).filter(|v| *v == 0.0)
}

pub(crate) fn percent(v: &str) -> Option<f64> {
    v.trim()
        .strip_suffix('%')
        .and_then(real)
        .map(|v| v / 100.0)
        .filter(|v| v.abs() < 1000.0)
}

/// `#rrggbb` → `RRGGBB`; saydam ve bilinmeyen `None`.
pub(crate) fn color(v: &str) -> Option<String> {
    let h = v.trim().strip_prefix('#')?;
    (h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| h.to_uppercase())
}

/// Zemin bu kadar koyuysa kendiliğinden renkli yazı beyaz olur (LibreOffice'in eşiği).
pub(crate) fn dark(hex: &str) -> bool {
    let Ok(v) = u32::from_str_radix(hex, 16) else {
        return false;
    };
    let [r, g, b] = [16, 8, 0].map(|s| (v >> s) & 0xFF);
    (b * 29 + g * 151 + r * 76) >> 8 <= 62
}

pub(crate) fn esc(t: &str) -> Cow<'_, str> {
    if !t.contains(['&', '<', '>', '"']) {
        return Cow::Borrowed(t);
    }
    let mut out = String::with_capacity(t.len() + 16);
    for c in t.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// Yineleme sayısı; `max`tan fazlası kesilir.
pub(crate) fn repeat(n: Node, name: &str, max: usize) -> usize {
    n.attr(name)
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, max)
}

/// `office:binary-data`: düz XML belgedeki resim.
pub(crate) fn base64(t: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(t.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for b in t.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = acc << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_colours() {
        assert_eq!(len("2.54cm"), Some(72.0));
        assert_eq!(len(" 1in "), Some(72.0));
        assert_eq!(len("0"), Some(0.0));
        for bad in ["", "5", "cm", "NaNcm", "infpt", "1e300cm", "abc"] {
            assert_eq!(len(bad), None, "{bad}");
        }
        assert_eq!(percent("58%"), Some(0.58));
        assert_eq!(percent("58"), None);
        assert_eq!(color("#00ff0a").as_deref(), Some("00FF0A"));
        assert_eq!(color("transparent"), None);
        assert!(dark("000080") && !dark("FF0000") && !dark("FFFFFF"));
    }

    #[test]
    fn only_paths_inside_the_package_are_read() {
        assert_eq!(inside("./Object 1/").as_deref(), Some("Object 1"));
        assert_eq!(inside("Pictures/a.png").as_deref(), Some("Pictures/a.png"));
        for out in [
            "",
            "http://x/a.png",
            "../a.png",
            "/etc/passwd",
            "file:///etc/passwd",
            "#a",
        ] {
            assert_eq!(inside(out), None, "{out}");
        }
    }

    #[test]
    fn base64_pictures() {
        assert_eq!(base64("aGVs\n bG8="), b"hello");
        assert_eq!(base64("?*"), b"");
    }

    #[test]
    fn harmless_doctypes_are_removed_and_entities_stay() {
        let mut t = String::from("<?xml?><!DOCTYPE x PUBLIC \"a\" \"b\"><x/>");
        blank_doctype(&mut t);
        assert_eq!(t, "<?xml?><x/>");
        let bomb = "<!DOCTYPE x [<!ENTITY a \"b\">]><x/>";
        let mut t = String::from(bomb);
        blank_doctype(&mut t);
        assert_eq!(t, bomb);
    }
}
