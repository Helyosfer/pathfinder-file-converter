//! Bulanık deneme: örnek belgelerin XML'ini rastgele bozar, çevirir; panik, donma ve dizgi
//! hatasını sayar. `bulanik <tur> <tohum> <belge…>`; yazı tipleri `PF_OFFICE_FONTS`. `PF_FUZZ_EPUB`
//! verilirse yalnız e-kitap denenir.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::time::Instant;

use pf_office::{
    docx_to_pdf, print_pptx, xlsx_to_csv, xlsx_to_pdf, ChapterLayout, EbookOptions, Fonts, Locale,
    Moment, OfficeError,
};

#[path = "../tests/denetim/mod.rs"]
mod denetim;

/// Sunumlardaki yenilenen tarihler de denensin.
const MOMENT: Option<Moment> = Some(Moment {
    year: 2026,
    month: 12,
    day: 24,
    hour: 23,
    minute: 0,
    second: 0,
});

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

const VALUES: &[&str] = &[
    "0",
    "-1",
    "1",
    "99999999",
    "-99999999",
    "2147483648",
    "1e308",
    "NaN",
    "",
    "auto",
    "x",
    "%1%9",
    "0.0001",
    "31680",
    "A1:XFD1048576",
    "ZZZ9999999",
    "both",
    "nil",
    "exact",
    "yyyy",
    "\u{202e}ş",
    "99999cm",
    "-3cm",
    "0.001pt",
    "250%",
    "as-char",
    "true",
];

/// Yazı tipi ve çizim dosyalarının (`.fntdata`, `.emf`, `.wmf`) baytlarını bozar.
fn spoil(b: &[u8], r: &mut Rng) -> Vec<u8> {
    let mut v = b.to_vec();
    for _ in 0..1 + r.next(6) {
        // Ölçüler ve sayılar baştadır; oraya daha sık vurulur.
        let near = if r.next(2) == 0 { 256 } else { v.len() };
        let at = r.next(near.min(v.len()));
        match r.next(8) {
            0 => v.truncate(at),
            1 => drop(v.drain(at..(at + r.next(64)).min(v.len()))),
            k => {
                if let Some(x) = v.get_mut(at) {
                    *x = match k {
                        2..=4 => [0, 1, 0x7F, 0x80, 0xFF][r.next(5)],
                        _ => *x ^ (1 << r.next(8)),
                    };
                }
            }
        }
    }
    v
}

fn mutate(t: &str, r: &mut Rng) -> String {
    let mut s = t.to_owned();
    for _ in 0..1 + r.next(4) {
        // Öznitelik değerleri: bozuk ama iyi biçimli XML, derindeki koda ulaşır.
        let marks: Vec<usize> = s.match_indices("=\"").map(|(i, _)| i + 2).collect();
        match r.next(10) {
            0..=6 if !marks.is_empty() => {
                let a = marks[r.next(marks.len())];
                if let Some(n) = s[a..].find('"') {
                    s.replace_range(a..a + n, VALUES[r.next(VALUES.len())]);
                }
            }
            7 => {
                // Bir öğeyi adıyla değiştir.
                let named = |i: usize| s.as_bytes().get(i + 1).is_some_and(u8::is_ascii_alphabetic);
                let tags: Vec<usize> = s
                    .match_indices('<')
                    .map(|(i, _)| i)
                    .filter(|i| named(*i))
                    .collect();
                if tags.len() > 2 {
                    let (a, b) = (tags[r.next(tags.len())], tags[r.next(tags.len())]);
                    let name = |i: usize| {
                        let e = s[i..].find([' ', '>', '/']).unwrap_or(1);
                        s[i..i + e].to_owned()
                    };
                    let (x, y) = (name(a), name(b));
                    s = s
                        .replace(&format!("{x}>"), &format!("{y}>"))
                        .replace(&format!("{x} "), &format!("{y} "));
                }
            }
            8 => {
                // Bir parçayı çoğalt.
                let gt: Vec<usize> = s.match_indices("/>").map(|(i, _)| i + 2).collect();
                if let Some(&a) = gt.get(r.next(gt.len())) {
                    let b = s[..a].rfind('<').unwrap_or(0);
                    let piece = s[b..a].repeat(1 + r.next(40));
                    s.insert_str(a, &piece);
                }
            }
            _ => {
                let mut b = s.into_bytes();
                let i = r.next(b.len());
                if let Some(x) = b.get_mut(i) {
                    *x = r.next(256) as u8;
                }
                s = String::from_utf8_lossy(&b).into_owned();
            }
        }
    }
    s
}

/// Bozuk belgeden çıkan e-kitap yine kurallara uymalı, ayar penceresinin gösterdiği bölümler de
/// kitaptakiler olmalı. Her turda başka bölme biçimi denenir.
fn book(data: &[u8], round: usize) -> Result<(), OfficeError> {
    let layouts = [
        ChapterLayout::Auto,
        ChapterLayout::TopHeading,
        ChapterLayout::EveryHeading,
        ChapterLayout::PageBreaks,
        ChapterLayout::Single,
    ];
    let opts = EbookOptions {
        title: Some("Ad".into()),
        author: Some("Yazar".into()),
        cover: round
            .is_multiple_of(2)
            .then(|| b"\x89PNG\r\n\x1a\n".to_vec()),
        chapters: layouts[round % layouts.len()],
        ..EbookOptions::default()
    };
    let plain = pf_office::docx_to_epub(data, "x", &EbookOptions::default());
    let made = pf_office::docx_to_epub(data, "x", &opts);
    let shown = pf_office::docx_ebook_preview(data, "x");
    assert_eq!(plain.is_ok(), made.is_ok());
    assert_eq!(made.is_ok(), shown.is_ok());
    let (plain, made, shown) = (plain?, made?, shown?);
    denetim::check(&plain.epub).unwrap_or_else(|e| panic!("ayarsız: {e}"));
    let toc = denetim::check(&made.epub)
        .unwrap_or_else(|e| panic!("{:?}: {e}", opts.chapters))
        .toc;
    let list = &shown.chapters[&opts.chapters];
    if opts.chapters != ChapterLayout::Auto {
        assert_eq!(list.count.max(1), toc.len());
    }
    assert_eq!(list.count.max(1), made.chapters);
    Ok(())
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let rounds: usize = a[0].parse().unwrap();
    let mut rng = Rng(a[1].parse::<u64>().unwrap() * 0x9E37_79B9 + 1);
    let fonts = Fonts::from_dir(Path::new(&std::env::var_os("PF_OFFICE_FONTS").unwrap()))
        .unwrap()
        .with_computer();
    std::panic::set_hook(Box::new(|i| {
        let why = i.payload();
        let why = why
            .downcast_ref::<String>()
            .map(String::as_str)
            .or(why.downcast_ref::<&str>().copied())
            .unwrap_or("");
        let why: String = why.chars().take(120).collect();
        eprintln!("PANIK {} {why}", i.location().unwrap());
    }));
    // Yalnız e-kitap denenir; PDF dizgisi turların çoğunu alır.
    let only_books = std::env::var_os("PF_FUZZ_EPUB").is_some();
    #[allow(clippy::type_complexity)]
    let docs: Vec<(String, Vec<(String, Vec<u8>)>)> = a[2..]
        .iter()
        .map(|p| {
            let mut z = zip::ZipArchive::new(Cursor::new(std::fs::read(p).unwrap())).unwrap();
            let parts = (0..z.len())
                .map(|i| {
                    let mut f = z.by_index(i).unwrap();
                    let mut b = vec![];
                    f.read_to_end(&mut b).unwrap();
                    (f.name().unwrap().into_owned(), b)
                })
                .collect();
            (p.clone(), parts)
        })
        .collect();
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    let mut slowest = 0;
    for round in 0..rounds {
        let (name, parts) = &docs[rng.next(docs.len())];
        // Çoğunlukla içeriği taşıyan bölümler bozulur.
        let main = rng.next(10) < 7;
        let xml: Vec<usize> = (0..parts.len())
            .filter(|i| parts[*i].0.ends_with(".xml") || parts[*i].0.ends_with(".rels"))
            .filter(|i| {
                !main
                    || [
                        "/slides/", "/sl", "/doc", "/sh", "/ch", "/dia", "content.", "styles.",
                    ]
                    .iter()
                    .any(|k| parts[*i].0.contains(k))
            })
            .collect();
        if xml.is_empty() {
            continue;
        }
        let ends = |n: &str, list: &[&str]| list.iter().any(|e| n.ends_with(e));
        let other: Vec<usize> = (0..parts.len())
            .filter(|i| ends(&parts[*i].0, &[".fntdata", ".emf", ".wmf", ".svg"]))
            .collect();
        let hit = if !other.is_empty() && rng.next(3) == 0 {
            other[rng.next(other.len())]
        } else {
            xml[rng.next(xml.len())]
        };
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (i, (n, b)) in parts.iter().enumerate() {
            z.start_file(n.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            if i == hit && ends(n, &[".fntdata", ".emf", ".wmf"]) {
                z.write_all(&spoil(b, &mut rng)).unwrap();
            } else if i == hit {
                z.write_all(mutate(&String::from_utf8_lossy(b), &mut rng).as_bytes())
                    .unwrap();
            } else {
                z.write_all(b).unwrap();
            }
        }
        let data = z.finish().unwrap().into_inner();
        let start = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if name.ends_with(".docx") {
                let made = book(&data, round);
                if only_books {
                    return made;
                }
                docx_to_pdf(&data, &fonts).map(|_| ())
            } else if name.ends_with(".pptx") {
                print_pptx(&data, &fonts, MOMENT).map(|_| ())
            } else if name.ends_with(".odt") {
                let made = pf_office::odt_to_docx(&data).and_then(|d| book(&d.data, round));
                if only_books {
                    return made;
                }
                pf_office::odt_to_pdf(&data, &fonts).map(|_| ())
            } else if name.ends_with(".ods") {
                pf_office::ods_to_pdf(&data, Locale::Tr, &fonts).map(|_| ())
            } else {
                // CSV boş olsa da PDF denenir: yalnız çizim taşıyan sayfalar vardır.
                let _ = xlsx_to_csv(&data, Locale::Tr);
                xlsx_to_pdf(&data, Locale::Tr, &fonts).map(|_| ())
            }
        }));
        let ms = start.elapsed().as_millis();
        slowest = slowest.max(ms);
        let key = match &r {
            Err(_) => "panik".to_owned(),
            Ok(Err(e)) => format!("{e:?}"),
            Ok(Ok(())) => "tamam".to_owned(),
        };
        if r.is_err() || matches!(r, Ok(Err(OfficeError::Encode))) || ms > 5000 {
            let ext = name.rsplit('.').next().unwrap_or("bin");
            let out = format!(
                "{}/{key}-{}-{round}-{ms}ms.{ext}",
                std::env::var("PF_FUZZ_OUT").unwrap(),
                a[1]
            );
            std::fs::write(out, &data).unwrap();
        }
        *count.entry(key).or_default() += 1;
        if round % 50 == 0 {
            typst::comemo::evict(0);
        }
    }
    println!("{count:?}, en yavaş {slowest} ms");
}
