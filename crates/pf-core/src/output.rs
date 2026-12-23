//! Çıktı adları. Adlar `OsStr` ile kurulur: UTF-8 olmayan dosya adları da bozulmadan kalır.

use std::ffi::{OsStr, OsString};

use crate::format::Format;

/// `n == 0` için `foto.jpg`, sonrakiler için `foto (1).jpg`, `foto (2).jpg` …
pub fn output_name(stem: &OsStr, target: Format, n: u32) -> OsString {
    let mut s = numbered(stem, n);
    s.push(".");
    s.push(target.ext());
    s
}

/// Çok sayfalı çıktılar için klasör adı: `rapor`, `rapor (1)` …
pub fn pages_dir_name(stem: &OsStr, n: u32) -> OsString {
    numbered(stem, n)
}

/// Klasör içindeki sayfa adı: `rapor-01.jpg`. Sıfır dolgusu toplam sayfa sayısına göre (en az 2
/// basamak), böylece dosya yöneticisinde sayfalar doğru sırada görünür.
pub fn page_name(stem: &OsStr, page: usize, total: usize, target: Format) -> OsString {
    let width = total.to_string().len().max(2);
    let mut s = stem.to_os_string();
    s.push(format!("-{page:0width$}.{}", target.ext()));
    s
}

fn numbered(stem: &OsStr, n: u32) -> OsString {
    let mut s = stem.to_os_string();
    if n > 0 {
        s.push(format!(" ({n})"));
    }
    s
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

    #[cfg(unix)]
    #[test]
    fn non_utf8_stem_survives() {
        use std::os::unix::ffi::OsStrExt;
        let stem = OsStr::from_bytes(b"ad\xff");
        let out = output_name(stem, Format::Png, 1);
        assert_eq!(out.as_bytes(), b"ad\xff (1).png");
    }
}
