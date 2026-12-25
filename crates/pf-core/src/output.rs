//! Çıktı adları. Adlar `OsStr` ile kurulur: UTF-8 olmayan dosya adları da bozulmadan kalır.

use std::ffi::{OsStr, OsString};

use crate::format::Format;

/// Bir dosya adına sığan uzunluk: Linux'ta bayt, Windows'ta UTF-16 birimi.
const MAX_NAME: usize = 255;

/// `n == 0` için `foto.jpg`, sonrakiler için `foto (1).jpg`, `foto (2).jpg` …
pub fn output_name(stem: &OsStr, target: Format, n: u32) -> OsString {
    joined(stem, &format!("{}.{}", number(n), target.ext()))
}

/// Çok sayfalı çıktılar için klasör adı: `rapor`, `rapor (1)` …
pub fn pages_dir_name(stem: &OsStr, n: u32) -> OsString {
    joined(stem, &number(n))
}

/// Klasör içindeki sayfa adı: `rapor-01.jpg`. Sıfır dolgusu toplam sayfa sayısına göre (en az 2
/// basamak), böylece dosya yöneticisinde sayfalar doğru sırada görünür.
pub fn page_name(stem: &OsStr, page: usize, total: usize, target: Format) -> OsString {
    let width = total.to_string().len().max(2);
    joined(stem, &format!("-{page:0width$}.{}", target.ext()))
}

fn number(n: u32) -> String {
    if n > 0 {
        format!(" ({n})")
    } else {
        String::new()
    }
}

/// Adın sonuna `end` eklenir. Birlikte sığmıyorlarsa ad kısalır: en uzun adlı dosya da (yanına
/// `… (1).pdf` diye) kaydedilebilsin.
fn joined(stem: &OsStr, end: &str) -> OsString {
    let size = |c: char| {
        if cfg!(windows) {
            c.len_utf16()
        } else {
            c.len_utf8()
        }
    };
    let length = |s: &str| s.chars().map(size).sum::<usize>();
    let room = MAX_NAME.saturating_sub(length(end));
    let mut out = match stem.to_str() {
        Some(name) if length(name) > room => {
            let mut used = 0;
            let kept = name.chars().take_while(|&c| {
                used += size(c);
                used <= room
            });
            kept.collect::<String>().trim_end().into()
        }
        _ => stem.to_os_string(),
    };
    out.push(end);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_numbered() {
        let stem = OsStr::new("foto");
        assert_eq!(output_name(stem, Format::Jpeg, 0), "foto.jpg");
        assert_eq!(output_name(stem, Format::Jpeg, 1), "foto (1).jpg");
        assert_eq!(
            output_name(OsStr::new("şöyle böyle"), Format::Webp, 2),
            "şöyle böyle (2).webp"
        );
    }

    #[test]
    fn pages() {
        let stem = OsStr::new("rapor");
        assert_eq!(page_name(stem, 3, 9, Format::Png), "rapor-03.png");
        assert_eq!(page_name(stem, 7, 120, Format::Jpeg), "rapor-007.jpg");
        assert_eq!(pages_dir_name(stem, 0), "rapor");
        assert_eq!(pages_dir_name(stem, 4), "rapor (4)");
    }

    #[test]
    fn a_name_too_long_for_its_number_is_shortened() {
        // Windows harfleri, Linux baytları sayar.
        let fits = if cfg!(windows) { 251 } else { 125 };
        let name = "ş".repeat(fits);
        let stem = OsStr::new(&name);
        let out = output_name(stem, Format::Pdf, 0);
        assert_eq!(out, OsString::from(format!("{name}.pdf")));
        let short = "ş".repeat(if cfg!(windows) { 247 } else { 123 });
        let numbered = output_name(stem, Format::Pdf, 1);
        assert_eq!(numbered, OsString::from(format!("{short} (1).pdf")));
        for n in [
            pages_dir_name(stem, 12),
            page_name(stem, 3, 1000, Format::Pdf),
        ] {
            let n = n.to_str().unwrap();
            let length = if cfg!(windows) {
                n.chars().count()
            } else {
                n.len()
            };
            assert!((250..=255).contains(&length), "{n}");
        }
        assert!(page_name(stem, 3, 1000, Format::Pdf)
            .to_str()
            .unwrap()
            .ends_with("ş-0003.pdf"));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_stem_survives() {
        use std::os::unix::ffi::OsStrExt;
        let stem = OsStr::from_bytes(b"ad\xff");
        let out = output_name(stem, Format::Png, 1);
        assert_eq!(out.as_bytes(), b"ad\xff (1).png");
    }
}
