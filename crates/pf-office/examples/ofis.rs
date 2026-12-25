//! Deneme için komut satırı:
//! `cargo run -p pf-office --example ofis -- <belge> <pdf|csv|epub> <çıktı> [tr|en]`
//! E-kitapta dördüncü değer bölme biçimi (`auto`, `topHeading` …), beşincisi kapak resmidir;
//! verilirse kitap ayarlı yazılır. `bolumler` bulunan bölümleri yazar, dosya üretmez.
//! Yazı tipleri `PF_OFFICE_FONTS` klasöründen okunur.

use std::path::{Path, PathBuf};
use std::time::Instant;

use pf_office::{
    docx_to_pdf, print_xlsx, xlsx_to_csv, Cells, ChapterLayout, EbookOptions, Fonts, Locale,
    Moment, Printing,
};

/// `[bölme biçimi] [kapak]`; ikisi de yoksa ayarsız kitap.
fn book(rest: &[String]) -> EbookOptions {
    let Some(layout) = rest.first() else {
        return EbookOptions::default();
    };
    EbookOptions {
        title: Some("Deneme <kitabı> & adı".into()),
        author: Some("Yazar \"Adı\"".into()),
        language: Some("tr".into()),
        cover: rest
            .get(1)
            .map(|p| std::fs::read(p).expect("kapak okunamadı")),
        chapters: match layout.as_str() {
            "topHeading" => ChapterLayout::TopHeading,
            "everyHeading" => ChapterLayout::EveryHeading,
            "pageBreaks" => ChapterLayout::PageBreaks,
            "single" => ChapterLayout::Single,
            _ => ChapterLayout::Auto,
        },
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [src, to, out, rest @ ..] = a.as_slice() else {
        eprintln!("kullanım: ofis <belge> <pdf|csv> <çıktı> [tr|en]");
        std::process::exit(2);
    };
    let locale = match rest.first().map(String::as_str) {
        Some("en") => Locale::En,
        _ => Locale::Tr,
    };
    let data = std::fs::read(src).expect("belge okunamadı");
    let ext = src.rsplit('.').next().unwrap_or("").to_lowercase();
    let open_text = matches!(ext.as_str(), "odt" | "ott" | "fodt");
    let started = Instant::now();
    let codes = |w: &[pf_office::Warning]| w.iter().map(|w| w.code()).collect::<Vec<_>>().join(" ");
    let result = if to == "docx" {
        // ODT'nin ara ürünü: hata ararken bakılır.
        pf_office::odt_to_docx(&data).map(|d| {
            std::fs::write(out, &d.data).expect("yazılamadı");
            format!("{} KB; uyarı: {}", d.data.len() / 1024, codes(&d.warnings))
        })
    } else if to == "bolumler" {
        pf_office::docx_ebook_preview(&data, "Deneme").map(|p| {
            for (layout, list) in &p.chapters {
                println!("{layout:?}: {}", list.count);
                for c in &list.items {
                    println!("  {}{}", "  ".repeat(c.level), c.title);
                }
            }
            let own = if p.own_cover {
                "resimle başlıyor"
            } else {
                "resimsiz başlıyor"
            };
            format!("{:?}, {:?}, {}, {own}", p.title, p.author, p.language)
        })
    } else if to == "epub" {
        if open_text {
            pf_office::odt_to_epub(&data, "Deneme", &book(rest))
        } else {
            pf_office::docx_to_epub(&data, "Deneme", &book(rest))
        }
        .map(|b| {
            std::fs::write(out, &b.epub).expect("yazılamadı");
            format!(
                "{} bölüm, {} KB; uyarı: {}",
                b.chapters,
                b.epub.len() / 1024,
                codes(&b.warnings)
            )
        })
    } else if to == "csv" {
        xlsx_to_csv(&data, locale).map(|r| {
            for (i, s) in r.sheets.iter().enumerate() {
                let path = match r.sheets.len() {
                    1 => PathBuf::from(out),
                    _ => Path::new(out).with_extension(format!("{}.csv", i + 1)),
                };
                std::fs::write(path, &s.data).expect("yazılamadı");
            }
            format!("{} sayfa; uyarı: {}", r.sheets.len(), codes(&r.warnings))
        })
    } else {
        let dir = std::env::var_os("PF_OFFICE_FONTS").expect("PF_OFFICE_FONTS gerekli");
        let mut fonts = Fonts::from_dir(Path::new(&dir)).expect("yazı tipleri okunamadı");
        // `PF_OFFICE_ALONE`: bilgisayarın yazı tiplerine bakılmaz; sonuç her bilgisayarda aynıdır.
        if std::env::var_os("PF_OFFICE_ALONE").is_none() {
            fonts = fonts.with_computer();
        }
        let r = if ext == "docx" {
            docx_to_pdf(&data, &fonts)
        } else if ext == "pptx" {
            pf_office::print_pptx(&data, &fonts, moment())
        } else if open_text {
            pf_office::odt_to_pdf(&data, &fonts)
        } else if matches!(ext.as_str(), "ods" | "ots" | "fods") {
            pf_office::ods_to_pdf(&data, locale, &fonts)
        } else {
            let file = Path::new(src).file_name().map(|n| n.to_string_lossy());
            let printing = Printing {
                file: file.as_deref().unwrap_or(""),
                now: moment(),
                // Yalnız LibreOffice'in PDF'iyle karşılaştırırken.
                cells: match std::env::var("PF_OFFICE_CELLS").as_deref() {
                    Ok("libreoffice") => Cells::LibreOffice,
                    _ => Cells::Excel,
                },
            };
            print_xlsx(&data, locale, &fonts, printing)
        };
        r.map(|r| {
            std::fs::write(out, &r.pdf).expect("yazılamadı");
            format!(
                "{} sayfa, {} KB; uyarı: {}",
                r.pages,
                r.pdf.len() / 1024,
                codes(&r.warnings)
            )
        })
    };
    match result {
        Ok(m) => println!("{m}; {} ms", started.elapsed().as_millis()),
        Err(e) => {
            eprintln!("hata: {e}");
            std::process::exit(1);
        }
    }
}

/// `PF_OFFICE_NOW` (`2026-12-24 04:20:00`), yoksa şimdi (UTC).
fn moment() -> Option<Moment> {
    let text = std::env::var("PF_OFFICE_NOW").ok().or_else(|| {
        let out = std::process::Command::new("date")
            .args(["-u", "+%Y-%m-%d %H:%M:%S"])
            .output();
        String::from_utf8(out.ok()?.stdout).ok()
    })?;
    let n: Vec<u32> = text
        .trim()
        .split(['-', ' ', ':'])
        .filter_map(|p| p.parse().ok())
        .collect();
    let [year, month, day, hour, minute, second] = n[..] else {
        return None;
    };
    Some(Moment {
        year: year as i32,
        month,
        day,
        hour,
        minute,
        second,
    })
}
