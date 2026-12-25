//! PDF sayfa aracı (`pf_convert::pdf_pages`). Belgeler testin içinde kurulur, çıktılar `lopdf` ile
//! yeniden açılıp denetlenir; görünüm, aracın kendi küçük resimleriyle karşılaştırılır.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use lopdf::{
    decode_text_string, dictionary, text_string, Dictionary, Document, Object, ObjectId, Stream,
};
use pf_convert::pdf_pages::{assemble, info, thumbnails, Mode, PageRef};
use pf_convert::{Control, ConvertError, Options, Output};

// ------------------------------------------------------------ belge kurma

/// Kurulmakta olan belge: her sayfada adı ve numarası yazılı, `F1` Helvetica.
struct Pdf {
    doc: Document,
    tree: ObjectId,
    font: ObjectId,
    pages: Vec<ObjectId>,
    root: Dictionary,
}

impl Pdf {
    fn new(name: &str, pages: usize) -> Self {
        let mut doc = Document::new();
        let tree = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        let pages = (0..pages)
            .map(|i| {
                let text = format!("BT /F1 24 Tf 40 200 Td ({name} {}) Tj ET", i + 1);
                let content = doc.add_object(stream(dictionary! {}, text.into_bytes()));
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => tree, "Contents" => content,
                    "MediaBox" => nums(&[0, 0, 300, 400]),
                    "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                })
            })
            .collect();
        Pdf {
            doc,
            tree,
            font,
            pages,
            root: Dictionary::new(),
        }
    }

    fn add(&mut self, o: impl Into<Object>) -> ObjectId {
        self.doc.add_object(o)
    }

    fn page(&mut self, i: usize) -> &mut Dictionary {
        self.doc.get_dictionary_mut(self.pages[i]).unwrap()
    }

    /// Sayfanın notlarına ekler.
    fn annot(&mut self, page: usize, mut d: Dictionary) -> ObjectId {
        d.set("Type", "Annot");
        d.set("P", self.pages[page]);
        if !d.has(b"Rect") {
            d.set("Rect", nums(&[10, 10, 110, 40]));
        }
        let id = self.add(d);
        let page = self.page(page);
        match page.get_mut(b"Annots") {
            Ok(Object::Array(a)) => a.push(id.into()),
            _ => page.set("Annots", vec![id.into()]),
        }
        id
    }

    fn save(mut self, dir: &Path, name: &str) -> PathBuf {
        let kids: Vec<Object> = self.pages.iter().map(|&p| p.into()).collect();
        let mut node = match self.doc.objects.remove(&self.tree) {
            Some(Object::Dictionary(d)) => d,
            _ => Dictionary::new(),
        };
        node.set("Type", "Pages");
        node.set("Count", kids.len() as i64);
        node.set("Kids", kids);
        self.doc.objects.insert(self.tree, node.into());
        self.root.set("Type", "Catalog");
        self.root.set("Pages", self.tree);
        let root = self.doc.add_object(self.root);
        self.doc.trailer.set("Root", root);
        let path = dir.join(name);
        self.doc.save(&path).unwrap();
        path
    }
}

fn stream(d: Dictionary, content: Vec<u8>) -> Object {
    Object::Stream(Stream::new(d, content))
}

fn nums(n: &[i64]) -> Object {
    Object::Array(n.iter().map(|&n| n.into()).collect())
}

/// Tek renkli küçük resim nesnesi; `seed` içeriği benzersiz ve sıkışmaz kılar.
fn picture(seed: u64) -> Object {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let px: Vec<u8> = (0..32 * 32 * 3)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    stream(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 32, "Height" => 32,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        },
        px,
    )
}

// ------------------------------------------------------------ çalıştırma ve okuma

fn at(source: usize, page: usize) -> PageRef {
    PageRef {
        source,
        page,
        rotate: 0,
    }
}

fn all(source: usize, pages: usize) -> Vec<PageRef> {
    (0..pages).map(|p| at(source, p)).collect()
}

fn run_with(
    sources: &[&PathBuf],
    pages: &[PageRef],
    mode: Mode,
    opts: &Options,
) -> Result<Output, ConvertError> {
    let cancel = AtomicBool::new(false);
    let sources: Vec<PathBuf> = sources.iter().map(|&p| p.clone()).collect();
    assemble(
        &sources,
        &[],
        pages,
        mode,
        opts,
        &Control::new(&cancel, &|_| {}),
    )
}

/// Tek PDF'e yazar; çıktının belgesi ve notları.
fn single(sources: &[&PathBuf], pages: &[PageRef]) -> (Document, Vec<&'static str>, PathBuf) {
    let out = run_with(sources, pages, Mode::Single, &Options::default()).unwrap();
    assert_eq!((out.files.len(), &out.dir), (1, &None));
    let doc = Document::load(&out.files[0]).unwrap();
    assert_eq!(doc.get_pages().len(), pages.len());
    (doc, out.notes, out.files[0].clone())
}

fn page_ids(doc: &Document) -> Vec<ObjectId> {
    doc.page_iter().collect()
}

fn texts(doc: &Document) -> Vec<String> {
    (1..=doc.get_pages().len() as u32)
        .map(|n| doc.extract_text(&[n]).unwrap().trim().to_string())
        .collect()
}

fn catalog(doc: &Document) -> &Dictionary {
    doc.catalog().unwrap()
}

/// Başvurusu izlenmiş girdi.
fn get<'a>(doc: &'a Document, d: &'a Dictionary, key: &str) -> &'a Object {
    d.get_deref(key.as_bytes(), doc)
        .unwrap_or_else(|_| panic!("{key} yok: {d:?}"))
}

fn dict<'a>(doc: &'a Document, d: &'a Dictionary, key: &str) -> &'a Dictionary {
    get(doc, d, key).as_dict().unwrap()
}

fn array<'a>(doc: &'a Document, d: &'a Dictionary, key: &str) -> &'a Vec<Object> {
    get(doc, d, key).as_array().unwrap()
}

fn text(doc: &Document, d: &Dictionary, key: &str) -> String {
    decode_text_string(get(doc, d, key)).unwrap()
}

fn annots(doc: &Document, page: usize) -> Vec<&Dictionary> {
    let page = doc.get_dictionary(page_ids(doc)[page]).unwrap();
    if !page.has(b"Annots") {
        return vec![];
    }
    array(doc, page, "Annots")
        .iter()
        .map(|a| doc.dereference(a).unwrap().1.as_dict().unwrap())
        .collect()
}

/// Belgedeki resim nesneleri.
fn pictures(doc: &Document) -> usize {
    doc.objects
        .values()
        .filter(|o| matches!(o, Object::Stream(s) if s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image")))
        .count()
}

/// Dosyanın ham baytlarında ya da açılmış nesnelerinde geçiyor mu.
fn mentions(doc: &Document, key: &str) -> bool {
    doc.objects.values().any(|o| format!("{o:?}").contains(key))
}

/// Belgenin yer imleri: (derinlik, başlık, gösterdiği sayfa).
fn outline(doc: &Document) -> Vec<(usize, String, Option<usize>)> {
    fn walk(
        doc: &Document,
        first: Option<&Object>,
        depth: usize,
        out: &mut Vec<(usize, String, Option<usize>)>,
    ) {
        let mut next = first;
        while let Some(o) = next {
            let d = doc.dereference(o).unwrap().1.as_dict().unwrap();
            let dest = match (d.get(b"Dest"), d.get(b"A")) {
                (Ok(dest), _) => Some(dest),
                (_, Ok(a)) => doc
                    .dereference(a)
                    .unwrap()
                    .1
                    .as_dict()
                    .unwrap()
                    .get(b"D")
                    .ok(),
                _ => None,
            };
            out.push((depth, text(doc, d, "Title"), dest.map(|d| target(doc, d))));
            walk(doc, d.get(b"First").ok(), depth + 1, out);
            next = d.get(b"Next").ok();
        }
    }
    let mut out = vec![];
    if let Ok(root) = catalog(doc).get_deref(b"Outlines", doc) {
        walk(doc, root.as_dict().unwrap().get(b"First").ok(), 0, &mut out);
    }
    out
}

fn target(doc: &Document, dest: &Object) -> usize {
    let page = dest.as_array().unwrap()[0].as_reference().unwrap();
    page_ids(doc)
        .iter()
        .position(|&p| p == page)
        .expect("hedef belgede yok")
}

fn thumbs(path: &Path) -> Vec<Vec<u8>> {
    let pages: Vec<u32> = info(path)
        .unwrap()
        .pages
        .iter()
        .map(|p| p.thumb.unwrap())
        .collect();
    let got = RefCell::new(vec![None; pages.len()]);
    let cancel = AtomicBool::new(false);
    thumbnails(
        path,
        &pages,
        200,
        &Control::new(&cancel, &|_| {}),
        &mut |n, jpeg| {
            got.borrow_mut()[n as usize] = jpeg;
        },
    )
    .unwrap();
    got.into_inner()
        .into_iter()
        .map(|j| j.expect("çizilemedi"))
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

// ------------------------------------------------------------ sayfalar

#[test]
fn merges_reorders_and_rotates_without_touching_the_sources() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Bir", 3);
    a.page(1).set("Rotate", 270);
    let a = a.save(d.path(), "bir.pdf");
    let b = Pdf::new("Iki", 2).save(d.path(), "iki.pdf");
    let before = (fs::read(&a).unwrap(), fs::read(&b).unwrap());
    let turned = |source, page, rotate| PageRef {
        source,
        page,
        rotate,
    };
    let pages = [
        at(1, 1),
        turned(0, 1, 90),
        turned(0, 0, -90),
        at(1, 0),
        turned(0, 2, 450),
    ];
    let (doc, notes, file) = single(&[&a, &b], &pages);
    assert_eq!(texts(&doc), ["Iki 2", "Bir 2", "Bir 1", "Iki 1", "Bir 3"]);
    let turns: Vec<i64> = page_ids(&doc)
        .iter()
        .map(|&p| {
            doc.get_dictionary(p)
                .unwrap()
                .get(b"Rotate")
                .and_then(Object::as_i64)
                .unwrap_or(0)
        })
        .collect();
    assert_eq!(turns, [0, 0, 270, 0, 90]);
    assert!(notes.is_empty(), "{notes:?}");
    // İlk kaynağın adı ve yanı; üzerine yazılmaz.
    assert_eq!(file, d.path().join("bir (1).pdf"));
    assert_eq!((fs::read(&a).unwrap(), fs::read(&b).unwrap()), before);
    assert_eq!(names(d.path()), ["bir (1).pdf", "bir.pdf", "iki.pdf"]);
    let (_, _, again) = single(&[&a, &b], &pages);
    assert_eq!(again, d.path().join("bir (2).pdf"));
}

#[test]
fn a_page_brings_what_it_inherited() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Ana", 2);
    let font = a.font;
    for i in 0..2 {
        let p = a.page(i);
        p.remove(b"MediaBox");
        p.remove(b"Resources");
    }
    a.doc.objects.insert(
        a.tree,
        dictionary! {
            "MediaBox" => nums(&[0, 0, 500, 700]),
            "CropBox" => nums(&[10, 20, 410, 620]),
            "Rotate" => 90,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        }
        .into(),
    );
    let a = a.save(d.path(), "a.pdf");
    let shown = &info(&a).unwrap().pages[1];
    assert_eq!((shown.width, shown.height), (600.0, 400.0));
    let look = thumbs(&a);
    let (doc, _, file) = single(&[&a], &[at(0, 1)]);
    let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
    assert_eq!(page.get(b"MediaBox").unwrap(), &nums(&[0, 0, 500, 700]));
    assert_eq!(page.get(b"CropBox").unwrap(), &nums(&[10, 20, 410, 620]));
    assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
    assert_eq!(texts(&doc), ["Ana 2"]);
    assert_eq!(thumbs(&file), look[1..]);

    // Belge bütünüyle alınınca ortak sözlük her sayfaya yeniden yazılmaz: 5.000 sayfa × 2.000 yazı
    // tipi gigabaytlarca bellek tutardı.
    let (doc, _, file) = single(&[&a], &all(0, 2));
    let shared = |i: usize| {
        let page = doc.get_dictionary(page_ids(&doc)[i]).unwrap();
        page.get(b"Resources").unwrap().as_reference().unwrap()
    };
    assert_eq!(shared(0), shared(1));
    assert_eq!(thumbs(&file), look);
}

/// 300 sayfanın resimleri tek kaynak sözlüğünde: bir sayfa ötekilerinkini taşımaz.
#[test]
fn one_page_does_not_carry_the_other_pages() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Tarama", 300);
    let mut images = Dictionary::new();
    for i in 0..300 {
        let id = a.add(picture(i));
        images.set(format!("Im{i}"), id);
    }
    // 7. resim bir form nesnesinin içinden, formun kendi kaynağı olmadan çağrılıyor.
    let form = a.add(stream(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => nums(&[0, 0, 300, 400]) },
        b"q 50 0 0 50 0 0 cm /Im7 Do Q".to_vec(),
    ));
    images.set("Fm0", form);
    let shared = {
        let font = a.font;
        a.add(dictionary! { "Font" => dictionary! { "F1" => font }, "XObject" => images })
    };
    for i in 0..300 {
        let extra = if i == 4 { " /Fm0 Do" } else { "" };
        let c = format!("q 200 0 0 200 50 50 cm /Im{i} Do Q{extra}");
        let c = a.add(stream(Dictionary::new(), c.into_bytes()));
        let p = a.page(i);
        p.set("Contents", c);
        p.set("Resources", shared);
    }
    let a = a.save(d.path(), "tarama.pdf");
    let look = thumbs(&a);
    assert!(fs::metadata(&a).unwrap().len() > 900_000);

    let (doc, _, file) = single(&[&a], &[at(0, 150)]);
    assert_eq!(pictures(&doc), 1);
    assert!(fs::metadata(&file).unwrap().len() < 8_000);
    assert_eq!(thumbs(&file), look[150..151]);

    let (doc, _, file) = single(&[&a], &[at(0, 4), at(0, 5)]);
    assert_eq!(pictures(&doc), 3, "4, 5 ve formun içindeki 7");
    assert_eq!(thumbs(&file), look[4..6]);

    // Bütün belge: kaynak sözlüğü ve resimler paylaşılmaya devam eder.
    let (doc, _, file) = single(&[&a], &all(0, 300));
    assert_eq!(pictures(&doc), 300);
    assert!(fs::metadata(&file).unwrap().len() < fs::metadata(&a).unwrap().len() * 11 / 10);
}

/// Harflerinin adı `S`, `P`, `K` olan yazı tipi, aynı anahtarları taşıyan etiket öğesi sanılmamalı.
#[test]
fn a_font_whose_letters_look_like_tag_keys_keeps_them() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Harf", 2);
    // Yazı tipinin kendi kaynakları: biri harflerden birinde geçiyor, öteki kullanılmıyor.
    let (used, other) = (a.add(picture(1)), a.add(picture(2)));
    let mut glyphs = Dictionary::new();
    for name in ["S", "P", "K", "Pg", "Type", "Subtype", "Rect"] {
        let draw = if name == "P" {
            "d0 400 0 0 400 0 0 cm /Im0 Do"
        } else {
            "0 0 400 400 d1 0 0 400 400 re f"
        };
        let g = format!("500 0 {draw}").into_bytes();
        let g = a.add(stream(dictionary! {}, g));
        glyphs.set(name, g);
    }
    let glyphs = a.add(glyphs);
    let font = a.add(dictionary! {
        "Type" => "Font", "Subtype" => "Type3", "FontBBox" => nums(&[0, 0, 500, 500]),
        "FontMatrix" => vec![Object::Real(0.001), 0.into(), 0.into(), Object::Real(0.001), 0.into(), 0.into()],
        "CharProcs" => glyphs, "FirstChar" => 65, "LastChar" => 67, "Widths" => nums(&[500, 500, 500]),
        "Encoding" => dictionary! { "Differences" => vec![65.into(), "S".into(), "P".into(), "K".into()] },
        "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => used, "Im1" => other } },
    });
    let content = a.add(stream(
        dictionary! {},
        b"BT /T3 90 Tf 40 200 Td (ABC) Tj ET".to_vec(),
    ));
    a.page(0).set("Contents", content);
    a.page(0).set(
        "Resources",
        dictionary! { "Font" => dictionary! { "T3" => font } },
    );
    let a = a.save(d.path(), "a.pdf");
    let look = thumbs(&a)[0].clone();
    for (pages, images) in [(all(0, 2), 2), (vec![at(0, 0)], 1)] {
        let (doc, _, out) = single(&[&a], &pages);
        assert_eq!(pictures(&doc), images);
        let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
        let font = dict(
            &doc,
            dict(&doc, dict(&doc, page, "Resources"), "Font"),
            "T3",
        );
        assert_eq!(dict(&doc, font, "CharProcs").len(), 7);
        assert!(thumbs(&out)[0] == look, "sayfa farklı görünüyor");
    }
}

#[test]
fn a_page_with_unreadable_content_keeps_all_its_resources() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Hasar", 2);
    let (used, other) = (a.add(picture(1)), a.add(picture(2)));
    let z = miniz_oxide::deflate::compress_to_vec_zlib(b"q 99 0 0 99 0 0 cm /Im0 Do Q", 6);
    let cut = z[..z.len() - 8].to_vec();
    let c = a.add(stream(dictionary! { "Filter" => "FlateDecode" }, cut));
    let p = a.page(0);
    p.set("Contents", c);
    p.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im0" => used, "Im1" => other } },
    );
    // Sayfanın içeriği sağlam ama çağırdığı form nesnesininki açılamıyor.
    let form = a.add(stream(
        dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => nums(&[0, 0, 99, 99]), "Filter" => "FlateDecode" },
        z[..z.len() - 8].to_vec(),
    ));
    let c = a.add(stream(dictionary! {}, b"/Fm0 Do".to_vec()));
    let p = a.page(1);
    p.set("Contents", c);
    p.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Fm0" => form, "Im0" => used, "Im1" => other } },
    );
    let a = a.save(d.path(), "a.pdf");
    for page in 0..2 {
        let (doc, ..) = single(&[&a], &[at(0, page)]);
        assert_eq!(pictures(&doc), 2);
    }
}

/// Yarıda kesilen içerik, sıkıştırma ayarı ya da ikinci bir süzgeci olsa da eksik sayılır.
#[test]
fn cut_content_is_noticed_behind_settings_and_other_filters() {
    let d = tempfile::tempdir().unwrap();
    // Son ad, verinin kesildiği yerin hemen önünde: okuyucular oraya kadarını çizer.
    let mut text = b"q 9 0 0 9 0 0 cm /Im0 Do Q ".repeat(200);
    text.extend(b"q 99 0 0 99 0 0 cm /Im1 Do Q ");
    text.extend(
        (0..4000u32).flat_map(|i| format!("{} {} m ", i * 7919 % 997, i * 31 % 599).into_bytes()),
    );
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&text, 6);
    let cut = z[..z.len() * 2 / 3].to_vec();
    let hex = |b: &[u8]| {
        b.iter()
            .flat_map(|b| format!("{b:02x}").into_bytes())
            .collect::<Vec<u8>>()
    };
    let ways = [
        (dictionary! { "Filter" => "FlateDecode" }, cut.clone()),
        (
            dictionary! { "Filter" => "FlateDecode", "DecodeParms" => dictionary! { "Predictor" => 1 } },
            cut.clone(),
        ),
        (
            dictionary! { "Filter" => vec!["ASCIIHexDecode".into(), "FlateDecode".into()] },
            hex(&cut),
        ),
    ];
    for (i, (filter, content)) in ways.into_iter().enumerate() {
        let mut a = Pdf::new("Kesik", 2);
        let images = [a.add(picture(1)), a.add(picture(2)), a.add(picture(3))];
        let c = a.add(stream(filter, content));
        a.page(0).set("Contents", c);
        let list = dictionary! { "Im0" => images[0], "Im1" => images[1], "Im2" => images[2] };
        a.page(0)
            .set("Resources", dictionary! { "XObject" => list });
        let a = a.save(d.path(), "a.pdf");
        let (doc, ..) = single(&[&a], &[at(0, 0)]);
        assert_eq!(pictures(&doc), 3, "{i}");
    }
}

/// Varsayılan renk uzayları içerikte adları geçmeden kullanılır: ayıklanırlarsa renkler değişirdi.
#[test]
fn default_colours_stay_although_no_page_names_them() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Renk", 2);
    let font = a.font;
    let calibrated = Object::Array(vec![
        "CalRGB".into(),
        dictionary! { "WhitePoint" => vec![Object::Real(0.95), 1.into(), Object::Real(1.09)] }
            .into(),
    ]);
    let spaces = dictionary! {
        "DefaultRGB" => calibrated.clone(), "DefaultGray" => "DeviceGray",
        "DefaultCMYK" => "DeviceCMYK", "Cs9" => calibrated,
    };
    a.page(0).set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font }, "ColorSpace" => spaces },
    );
    let a = a.save(d.path(), "a.pdf");
    let (doc, ..) = single(&[&a], &[at(0, 0)]);
    let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
    let kept = dict(&doc, dict(&doc, page, "Resources"), "ColorSpace");
    let mut kept: Vec<&[u8]> = kept.iter().map(|(k, _)| &k[..]).collect();
    kept.sort_unstable();
    assert_eq!(kept, [&b"DefaultCMYK"[..], b"DefaultGray", b"DefaultRGB"]);
}

/// Sayfadan belgenin başka yerlerine giden özel başvurular izlenmez: gerisi de peşinden gelirdi.
#[test]
fn private_references_do_not_drag_other_parts_along() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Ozel", 2);
    let (first, second) = (a.add(picture(1)), a.add(picture(2)));
    // Türü yazılmamış sayfa, kutusu olmayan form alanı ve dosyanın iç düzenine ait bir akış.
    let other = a.pages[1];
    a.page(1).remove(b"Type");
    a.page(1).set("Resim", first);
    let field = a.add(dictionary! { "FT" => "Tx", "T" => text_string("gizli"), "Resim" => second });
    a.root
        .set("AcroForm", dictionary! { "Fields" => vec![field.into()] });
    let inner = a.add(stream(dictionary! { "Type" => "ObjStX" }, b"-".to_vec()));
    a.page(0)
        .set("Ozel", vec![other.into(), field.into(), inner.into()]);
    let a = a.save(d.path(), "a.pdf");
    let mut data = fs::read(&a).unwrap();
    let at_type = data.windows(6).position(|w| w == b"ObjStX").unwrap();
    data[at_type + 5] = b'm';
    fs::write(&a, data).unwrap();
    let (doc, ..) = single(&[&a], &[at(0, 0)]);
    assert_eq!(pictures(&doc), 0);
    let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
    let null = Object::Null;
    assert_eq!(
        array(&doc, page, "Ozel"),
        &[null.clone(), null.clone(), null]
    );
}

#[test]
fn shared_objects_are_written_once_and_a_repeated_page_works() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Logo", 6);
    let logo = a.add(picture(9));
    let font = a.font;
    for i in 0..6 {
        a.page(i).set(
            "Resources",
            dictionary! {
                "Font" => dictionary! { "F1" => font },
                "XObject" => dictionary! { "Im0" => logo },
            },
        );
        let c = a.add(stream(
            Dictionary::new(),
            format!("/Im0 Do BT /F1 9 Tf (Logo {}) Tj ET", i + 1).into_bytes(),
        ));
        a.page(i).set("Contents", c);
    }
    let a = a.save(d.path(), "a.pdf");
    let (doc, ..) = single(&[&a], &[at(0, 0), at(0, 3), at(0, 0), at(0, 5), at(0, 0)]);
    assert_eq!(pictures(&doc), 1);
    assert_eq!(
        texts(&doc),
        ["Logo 1", "Logo 4", "Logo 1", "Logo 6", "Logo 1"]
    );
}

#[test]
fn a_broken_page_tree_neither_hangs_nor_loses_pages() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Agac", 3);
    // Türü yazılmamış ara düğüm, kendine dönen düğüm, listede yinelenen sayfa.
    let tree = a.tree;
    let node = a.doc.new_object_id();
    let kids: Vec<Object> = vec![
        a.pages[1].into(),
        node.into(),
        tree.into(),
        a.pages[2].into(),
    ];
    a.doc.objects.insert(
        node,
        dictionary! { "Parent" => tree, "Kids" => kids }.into(),
    );
    a.pages = vec![a.pages[0], node, a.pages[0]];
    let a = a.save(d.path(), "a.pdf");
    let i = info(&a).unwrap();
    assert_eq!(i.pages.len(), 4);
    let (doc, ..) = single(&[&a], &all(0, 4));
    assert_eq!(texts(&doc), ["Agac 1", "Agac 2", "Agac 3", "Agac 1"]);
}

/// Nesnenin başlığını bozar: yeri tabloda yazılı kalır ama okunamaz.
fn break_object(path: &Path, id: ObjectId) {
    let mut data = fs::read(path).unwrap();
    let head = format!("\n{} 0 obj", id.0).into_bytes();
    let at = data.windows(head.len()).position(|w| w == head).unwrap();
    data[at + 1] = b'x';
    fs::write(path, data).unwrap();
}

/// Hasarlı bir resim yüzünden bütün iş durmaz ama eksik bildirilir; okunamayan sayfa atlanmaz.
#[test]
fn unreadable_parts_are_reported_and_an_unreadable_page_stops_the_job() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Hasar", 3);
    let bad = a.add(picture(1));
    let c = b"q 90 0 0 90 0 0 cm /Im0 Do Q".to_vec();
    let c = a.add(stream(dictionary! {}, c));
    a.page(1).set("Contents", c);
    a.page(1).set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im0" => bad } },
    );
    let last = a.pages[2];
    let a = a.save(d.path(), "a.pdf");
    assert!(single(&[&a], &all(0, 3)).1.is_empty());
    break_object(&a, bad);
    let (doc, notes, _) = single(&[&a], &all(0, 3));
    assert_eq!(notes, ["damaged"]);
    assert_eq!(texts(&doc), ["Hasar 1", "", "Hasar 3"]);
    assert!(single(&[&a], &[at(0, 0), at(0, 2)]).1.is_empty());

    break_object(&a, last);
    assert_eq!(info(&a), Err(ConvertError::Decode));
    let run = run_with(&[&a], &[at(0, 0)], Mode::Single, &Options::default());
    assert_eq!(run, Err(ConvertError::Decode));
}

/// Okunamayan yorum, yer imi ya da etiket de sessizce kaybolmaz.
#[test]
fn an_unreadable_comment_bookmark_or_tag_is_reported() {
    let d = tempfile::tempdir().unwrap();
    let broken = |path: &Path, find: &dyn Fn(&Document) -> ObjectId| {
        let copy = path.with_extension("bozuk.pdf");
        fs::copy(path, &copy).unwrap();
        break_object(&copy, find(&Document::load(path).unwrap()));
        single(&[&copy], &all(0, info(&copy).unwrap().pages.len())).1
    };
    let id = |o: &Object| o.as_reference().unwrap();
    let a = linked(d.path());
    let note = broken(&a, &|doc| {
        let page = doc.get_dictionary(page_ids(doc)[0]).unwrap();
        id(&array(doc, page, "Annots")[1])
    });
    assert_eq!(note, ["damaged"]);
    let mark = broken(&a, &|doc| {
        let first = dict(doc, dict(doc, catalog(doc), "Outlines"), "First");
        id(first.get(b"Next").unwrap())
    });
    assert_eq!(mark, ["damaged"]);
    let tag = broken(&tagged(d.path(), "etiket.pdf"), &|doc| {
        let top = dict(doc, dict(doc, catalog(doc), "StructTreeRoot"), "K");
        id(&array(doc, top, "K")[0])
    });
    assert_eq!(tag, ["conformance", "tags"]);
}

/// Sınırı aşan derinlikteki yer imleri kesilir; bu da sessizce olmaz.
#[test]
fn bookmarks_beyond_the_depth_limit_are_reported() {
    let d = tempfile::tempdir().unwrap();
    let make = |levels: usize| {
        let mut a = Pdf::new("Derin", 1);
        let page = Object::Array(vec![a.pages[0].into(), "Fit".into()]);
        let root = a.doc.new_object_id();
        let ids: Vec<ObjectId> = (0..levels).map(|_| a.doc.new_object_id()).collect();
        for (i, id) in ids.iter().enumerate() {
            let mut item = dictionary! { "Title" => text_string("x"), "Dest" => page.clone() };
            if let Some(sub) = ids.get(i + 1) {
                item.set("First", *sub);
                item.set("Last", *sub);
            }
            a.doc.objects.insert(*id, item.into());
        }
        let list = dictionary! { "First" => ids[0], "Last" => ids[0] };
        a.doc.objects.insert(root, list.into());
        a.root.set("Outlines", root);
        let a = a.save(d.path(), "a.pdf");
        let (doc, notes, _) = single(&[&a], &all(0, 1));
        (outline(&doc).len(), notes)
    };
    assert_eq!(make(40), (40, vec![]));
    let (kept, notes) = make(60);
    assert!((40..60).contains(&kept));
    assert_eq!(notes, ["damaged"]);
}

/// Yüzlerce basamaklı bir sayı, okuyucuların çoğunda yazılı olduğu nesnenin tamamını düşürür.
#[test]
fn absurd_numbers_cost_neither_the_page_nor_the_link() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Sayi", 2);
    let huge = || Object::Real(1e300);
    a.page(0)
        .set("MediaBox", vec![0.into(), 0.into(), 612.into(), huge()]);
    let to = vec![a.pages[1].into(), "XYZ".into(), huge(), 5.into()];
    a.annot(0, dictionary! { "Subtype" => "Link", "Dest" => to });
    let a = a.save(d.path(), "a.pdf");
    let source = fs::read(&a).unwrap();
    assert!(source.windows(200).any(|w| w.iter().all(|b| *b == b'0')));

    let (doc, _, out) = single(&[&a], &all(0, 2));
    let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
    assert_eq!(get(&doc, page, "MediaBox"), &nums(&[0, 0, 612, 792]));
    let link = annots(&doc, 0)[0];
    assert_eq!(target(&doc, get(&doc, link, "Dest")), 1);
    let x = &array(&doc, link, "Dest")[2];
    assert!(x.as_float().is_ok_and(f32::is_finite), "{x:?}");
    assert_eq!(info(&out).unwrap().pages.len(), 2);
}

// ------------------------------------------------------------ bağlantılar ve yer imleri

/// Beş sayfa; ilkinde altı bağlantı, belgede adlı hedefler ve iki düzeyli yer imleri.
fn linked(dir: &Path) -> PathBuf {
    let mut a = Pdf::new("Bag", 5);
    let p = a.pages.clone();
    let xyz = |page: ObjectId| {
        Object::Array(vec![
            page.into(),
            "XYZ".into(),
            0.into(),
            300.into(),
            Object::Null,
        ])
    };
    let link = |key: &str, v: Object| {
        let mut l = dictionary! { "Subtype" => "Link" };
        l.set(key, v);
        l
    };
    a.annot(0, link("Dest", xyz(p[2])));
    a.annot(0, link("Dest", xyz(p[3])));
    a.annot(0, link("Dest", Object::string_literal("bolum2")));
    a.annot(
        0,
        link("A", dictionary! { "S" => "GoTo", "D" => "eski" }.into()),
    );
    a.annot(
        0,
        link(
            "A",
            dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.org") }
                .into(),
        ),
    );
    // Silinen sayfaya gidip sonra adres açan zincir: adres kalır.
    a.annot(
        0,
        link(
            "A",
            dictionary! {
                "S" => "GoTo", "D" => xyz(p[1]),
                "Next" => dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.org/2") },
            }
            .into(),
        ),
    );
    let dests = a.add(dictionary! {
        "Names" => vec![
            Object::string_literal("bolum2"),
            dictionary! { "D" => xyz(p[4]) }.into(),
            Object::string_literal("gitti"),
            xyz(p[1]),
        ],
    });
    a.root.set("Names", dictionary! { "Dests" => dests });
    a.root.set("Dests", dictionary! { "eski" => xyz(p[2]) });

    // Kitap > [Giriş (s.1), Bölüm 1 (s.2, silinecek) > [1.1 (s.3), 1.2 (s.4, silinecek)], Ek (s.4)]
    let root = a.doc.new_object_id();
    let ids: Vec<ObjectId> = (0..5).map(|_| a.doc.new_object_id()).collect();
    let item = |title: &str, parent: ObjectId, dest: Object| {
        dictionary! { "Title" => text_string(title), "Parent" => parent, "Dest" => dest }
    };
    let mut intro = item("Giriş", root, xyz(p[0]));
    intro.set("Next", ids[1]);
    // Rengi ve biçimi başka nesnelerde yazılı (kurala uygun).
    let (one, two) = (a.add(1), a.add(2));
    intro.set("C", vec![one.into(), 0.into(), 0.into()]);
    intro.set("F", two);
    let mut part = item("Bölüm 1", root, Object::string_literal("gitti"));
    part.set("Prev", ids[0]);
    part.set("Next", ids[4]);
    part.set("First", ids[2]);
    part.set("Last", ids[3]);
    part.set("Count", 2);
    let mut one = item("1.1", ids[1], xyz(p[2]));
    one.set("Next", ids[3]);
    let mut two = item("1.2", ids[1], xyz(p[3]));
    two.set("Prev", ids[2]);
    let mut extra = item("Ek", root, xyz(p[3]));
    extra.set("Prev", ids[1]);
    for (id, o) in ids.iter().zip([intro, part, one, two, extra]) {
        a.doc.objects.insert(*id, o.into());
    }
    a.doc.objects.insert(
        root,
        dictionary! { "Type" => "Outlines", "First" => ids[0], "Last" => ids[4], "Count" => 5 }
            .into(),
    );
    a.root.set("Outlines", root);
    a.root.set("PageMode", "UseOutlines");
    // Belge 3. sayfada açılır.
    a.root.set(
        "OpenAction",
        dictionary! { "S" => "GoTo", "D" => xyz(p[2]) },
    );
    a.save(dir, "bag.pdf")
}

#[test]
fn links_and_bookmarks_follow_the_kept_pages() {
    let d = tempfile::tempdir().unwrap();
    let a = linked(d.path());
    // Bütün belge, ters sırada: hepsi yerli yerinde.
    let back: Vec<PageRef> = (0..5).rev().map(|p| at(0, p)).collect();
    let (doc, ..) = single(&[&a], &back);
    assert_eq!(
        outline(&doc),
        [
            (0, "Giriş".into(), Some(4)),
            (0, "Bölüm 1".into(), Some(3)),
            (1, "1.1".into(), Some(2)),
            (1, "1.2".into(), Some(1)),
            (0, "Ek".into(), Some(1)),
        ]
    );
    assert_eq!(annots(&doc, 4).len(), 6);
    assert_eq!(target(&doc, get(&doc, catalog(&doc), "OpenAction")), 2);
    // Adlı yerler: dışarıdan `bag.pdf#bolum2` diye verilen bağlantı yeni dosyada da çalışır.
    let places = |doc: &Document| -> Vec<(String, usize)> {
        let list = dict(doc, dict(doc, catalog(doc), "Names"), "Dests");
        array(doc, list, "Names")
            .chunks(2)
            .map(|p| (decode_text_string(&p[0]).unwrap(), target(doc, &p[1])))
            .collect()
    };
    let named = |n: &str, page| (n.to_string(), page);
    assert_eq!(
        places(&doc),
        [named("bolum2", 0), named("eski", 2), named("gitti", 3)]
    );

    // 1., 3. ve 5. sayfa.
    let (doc, ..) = single(&[&a], &[at(0, 0), at(0, 2), at(0, 4)]);
    assert_eq!(
        outline(&doc),
        [
            (0, "Giriş".into(), Some(0)),
            (0, "Bölüm 1".into(), Some(1)),
            (1, "1.1".into(), Some(1)),
        ]
    );
    let root = dict(&doc, catalog(&doc), "Outlines");
    assert_eq!(root.get(b"Count").unwrap().as_i64().unwrap(), 3);
    let intro = dict(&doc, root, "First");
    assert_eq!(intro.get(b"C").unwrap(), &nums(&[1, 0, 0]));
    assert_eq!(intro.get(b"F").unwrap(), &2.into());
    let kept = annots(&doc, 0);
    let goes: Vec<Option<usize>> = kept
        .iter()
        .map(|l| match (l.get(b"Dest"), l.get(b"A")) {
            (Ok(d), _) => Some(target(&doc, d)),
            (_, Ok(a)) => a.as_dict().unwrap().get(b"D").ok().map(|d| target(&doc, d)),
            _ => panic!("ölü bağlantı"),
        })
        .collect();
    assert_eq!(goes, [Some(1), Some(2), Some(1), None, None]);
    let view = kept[0].get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(view[1..4], ["XYZ".into(), 0.into(), 300.into()]);
    let next = kept[4].get(b"A").unwrap().as_dict().unwrap();
    assert_eq!(text(&doc, next, "URI"), "https://example.org/2");
    assert_eq!(places(&doc), [named("bolum2", 2), named("eski", 1)]);

    // Yinelenen sayfada belgenin geneli ilk kopyayı gösterir.
    let twice = [at(0, 4), at(0, 0), at(0, 4)];
    let (doc, ..) = single(&[&a], &twice);
    assert_eq!(places(&doc), [named("bolum2", 0)]);
    // Birleştirilen belgelerde aynı ad başka yeri gösterebilir: adlar taşınmaz.
    let (doc, ..) = single(&[&a, &a], &[at(0, 4), at(1, 4)]);
    assert!(!catalog(&doc).has(b"Names"));

    // Yer imi hiçbir sayfasını göstermeyen parça yer imi listesiz ve o bölme kapalı açılır.
    let (doc, ..) = single(&[&a], &[at(0, 4)]);
    assert!(!catalog(&doc).has(b"Outlines") && !catalog(&doc).has(b"PageMode"));
    assert!(!mentions(&doc, "gitti"));
}

/// Web adreslerinin kökü belgenin geneline yazılmış olabilir. Birleştirilen belgede kök taşınamaz (öteki
/// belgenin göreli adresleri de ona bağlanırdı): göreli adresler tamamlanır.
#[test]
fn relative_web_links_survive_a_merge() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Kok", 2);
    for to in [
        "ek/liste.html",
        "https://example.org/tam",
        "mailto:a@example.org",
    ] {
        let to = dictionary! { "S" => "URI", "URI" => Object::string_literal(to) };
        a.annot(0, dictionary! { "Subtype" => "Link", "A" => to });
    }
    let base = Object::string_literal("https://example.com/belge/index.html");
    a.root.set("URI", dictionary! { "Base" => base });
    let a = a.save(d.path(), "a.pdf");
    let b = Pdf::new("Duz", 1).save(d.path(), "b.pdf");
    let links = |doc: &Document| -> Vec<String> {
        let links = annots(doc, 0).into_iter();
        links.map(|l| text(doc, dict(doc, l, "A"), "URI")).collect()
    };
    let (doc, ..) = single(&[&a, &b], &[at(0, 0), at(1, 0)]);
    let rest = ["https://example.org/tam", "mailto:a@example.org"];
    assert_eq!(links(&doc)[0], "https://example.com/belge/ek/liste.html");
    assert_eq!(links(&doc)[1..], rest);
    assert!(!catalog(&doc).has(b"URI"));
    // Tek belgeden alınan sayfalar kökü yanında götürür.
    let (doc, ..) = single(&[&a], &[at(0, 0)]);
    assert_eq!(links(&doc)[0], "ek/liste.html");
    assert_eq!(links(&doc)[1..], rest);
    assert!(catalog(&doc).has(b"URI"));
}

/// Web adresine giden yer imi, belgenin alınan sayfalarını gösteren bir yer imi kaldıysa kalır; kapalı
/// başlık kapalı kalır.
#[test]
fn web_bookmarks_need_company_and_closed_headings_stay_closed() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Yer", 2);
    let fit = Object::Array(vec![a.pages[0].into(), "Fit".into()]);
    let root = a.doc.new_object_id();
    let web = dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.org") };
    let web = a.add(dictionary! { "Title" => text_string("Site"), "Parent" => root, "A" => web });
    let head = a.doc.new_object_id();
    let sub = a.add(
        dictionary! { "Title" => text_string("Alt"), "Parent" => head, "Dest" => fit.clone() },
    );
    a.doc.objects.insert(
        head,
        dictionary! {
            "Title" => text_string("Baslik"), "Parent" => root, "Dest" => fit,
            "First" => sub, "Last" => sub, "Count" => -1, "Next" => web,
        }
        .into(),
    );
    a.doc.objects.insert(
        root,
        dictionary! { "First" => head, "Last" => web, "Count" => 2 }.into(),
    );
    a.root.set("Outlines", root);
    let a = a.save(d.path(), "a.pdf");

    let (doc, ..) = single(&[&a], &[at(0, 0)]);
    let titles: Vec<String> = outline(&doc).into_iter().map(|m| m.1).collect();
    assert_eq!(titles, ["Baslik", "Alt", "Site"]);
    let root = dict(&doc, catalog(&doc), "Outlines");
    assert_eq!(root.get(b"Count").unwrap(), &2.into());
    let head = dict(&doc, root, "First");
    assert_eq!(head.get(b"Count").unwrap(), &(-1).into());
    let (doc, ..) = single(&[&a], &[at(0, 1)]);
    assert!(!catalog(&doc).has(b"Outlines"));
}

// ------------------------------------------------------------ form alanları

/// Tek metin alanlı belge; `font`: alanın yazı tipinin gerçek adı (`Helv` adıyla).
fn form(dir: &Path, name: &str, value: &str, font: &str) -> PathBuf {
    let mut a = Pdf::new(name, 2);
    let font = a.add(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => font, "Encoding" => "WinAnsiEncoding",
    });
    let field = a.annot(
        0,
        dictionary! {
            "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("ad"), "V" => text_string(value),
            "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
        },
    );
    // İki kutulu alan: biri 1., biri 2. sayfada.
    let pair = a.doc.new_object_id();
    let boxes: Vec<Object> = (0..2)
        .map(|p| {
            a.annot(p, dictionary! { "Subtype" => "Widget", "Parent" => pair })
                .into()
        })
        .collect();
    a.doc.objects.insert(
        pair,
        dictionary! {
            "FT" => "Tx", "T" => text_string("ortak"), "V" => text_string(value), "Kids" => boxes,
        }
        .into(),
    );
    a.annot(
        1,
        dictionary! {
            "Subtype" => "Link",
            "A" => dictionary! {
                "S" => "ResetForm", "Fields" => vec![text_string("ad"), text_string("ortak.alt")],
            },
        },
    );
    // Toplam alanı "ad"ı okuyan bir hesap betiği taşır.
    let sum = a.annot(
        1,
        dictionary! {
            "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("toplam"),
            "AA" => dictionary! { "C" => dictionary! {
                "S" => "JavaScript",
                "JS" => Object::string_literal("event.value = this.getField(\"ad\").value"),
            } },
        },
    );
    a.root.set(
        "AcroForm",
        dictionary! {
            "Fields" => vec![field.into(), pair.into(), sum.into()],
            "DR" => dictionary! { "Font" => dictionary! { "Helv" => font } },
            "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
            "CO" => vec![sum.into()],
        },
    );
    a.save(dir, &format!("{name}.pdf"))
}

fn fields(doc: &Document) -> Vec<(String, &Dictionary)> {
    let form = dict(doc, catalog(doc), "AcroForm");
    array(doc, form, "Fields")
        .iter()
        .map(|f| {
            let d = doc.dereference(f).unwrap().1.as_dict().unwrap();
            (text(doc, d, "T"), d)
        })
        .collect()
}

#[test]
fn equal_field_names_from_two_files_stay_two_fields() {
    let d = tempfile::tempdir().unwrap();
    let a = form(d.path(), "a", "Ayşe", "Helvetica");
    let b = form(d.path(), "b", "Mehmet", "Courier");
    let mut pages = all(0, 2);
    pages.extend(all(1, 2));
    let (doc, notes, _) = single(&[&a, &b], &pages);
    let got: Vec<(String, Option<String>)> = fields(&doc)
        .iter()
        .map(|(n, d)| (n.clone(), d.has(b"V").then(|| text(&doc, d, "V"))))
        .collect();
    let want = |n: &str, v: Option<&str>| (n.to_string(), v.map(String::from));
    assert_eq!(
        got,
        [
            want("ad", Some("Ayşe")),
            want("ortak", Some("Ayşe")),
            want("toplam", None),
            want("ad_2", Some("Mehmet")),
            want("ortak_2", Some("Mehmet")),
            want("toplam_2", None),
        ]
    );
    // Aynı adlı ama farklı yazı tipi karışmaz.
    let form_dict = dict(&doc, catalog(&doc), "AcroForm");
    let fonts = dict(&doc, dict(&doc, form_dict, "DR"), "Font");
    let base = |da: &str| {
        let name = da.trim_start_matches('/').split(' ').next().unwrap();
        dict(&doc, fonts, name)
            .get(b"BaseFont")
            .unwrap()
            .as_name()
            .unwrap()
            .to_vec()
    };
    let all_fields = fields(&doc);
    assert_eq!(base(&text(&doc, all_fields[0].1, "DA")), b"Helvetica");
    assert_eq!(base(&text(&doc, all_fields[3].1, "DA")), b"Courier");
    // Kutular alanlarına, alanlar kutularına bağlı.
    for i in [1, 4] {
        let kids = array(&doc, all_fields[i].1, "Kids");
        assert_eq!(kids.len(), 2);
        for k in kids {
            let k = doc.get_dictionary(k.as_reference().unwrap()).unwrap();
            assert_eq!(dict(&doc, k, "Parent"), all_fields[i].1);
        }
    }
    // Kendi yazı biçimi olmayan alan, belgesinin varsayılanını yanında götürür.
    assert!(!all_fields[1].1.has(b"DA"));
    assert_eq!(base(&text(&doc, all_fields[4].1, "DA")), b"Courier");
    // "Temizle" düğmeleri kendi belgelerinin alanlarını temizler.
    let reset = |page: usize| {
        let action = dict(&doc, annots(&doc, page)[1], "A");
        array(&doc, action, "Fields").clone()
    };
    assert_eq!(reset(1), [text_string("ad"), text_string("ortak.alt")]);
    assert_eq!(reset(3), [text_string("ad_2"), text_string("ortak_2.alt")]);
    // İkinci belgenin hesabı artık birincinin alanını okurdu: betik düşer ve söylenir.
    assert!(all_fields[2].1.has(b"AA") && !all_fields[5].1.has(b"AA"));
    assert_eq!(array(&doc, form_dict, "CO").len(), 1);
    assert_eq!(notes, ["formScripts"]);

    // Aynı belgenin kendisiyle birleşmesi de iki ayrı alan demektir; yazı tipi ortak kalır.
    let mut pages = all(0, 2);
    pages.extend(all(1, 2));
    let (doc, ..) = single(&[&a, &a], &pages);
    let n: Vec<String> = fields(&doc).into_iter().map(|f| f.0).collect();
    assert_eq!(n, ["ad", "ortak", "toplam", "ad_2", "ortak_2", "toplam_2"]);
    let fonts = dict(
        &doc,
        dict(&doc, dict(&doc, catalog(&doc), "AcroForm"), "DR"),
        "Font",
    );
    assert_eq!(fonts.len(), 1);
}

#[test]
fn only_the_fields_of_kept_pages_remain() {
    let d = tempfile::tempdir().unwrap();
    let a = form(d.path(), "a", "Ayşe", "Helvetica");
    let (doc, ..) = single(&[&a], &[at(0, 0)]);
    let f = fields(&doc);
    assert_eq!(
        f.iter().map(|f| f.0.as_str()).collect::<Vec<_>>(),
        ["ad", "ortak"]
    );
    assert_eq!(array(&doc, f[1].1, "Kids").len(), 1);
    assert_eq!(text(&doc, f[1].1, "V"), "Ayşe");
    assert!(!dict(&doc, catalog(&doc), "AcroForm").has(b"CO"));
    // Aynı sayfanın iki kopyası: iki bağımsız alan.
    let (doc, ..) = single(&[&a], &[at(0, 0), at(0, 0)]);
    let n: Vec<String> = fields(&doc).into_iter().map(|f| f.0).collect();
    assert_eq!(n, ["ad", "ortak", "ad_2", "ortak_2"]);
    assert_eq!(annots(&doc, 0).len(), 2);
    assert_eq!(annots(&doc, 1).len(), 2);
}

/// Bozuk belgede kutunun üstü olarak sayfa yazılmış: sayfa alan sanılıp bozulmaz.
#[test]
fn a_widget_whose_parent_is_the_page_does_not_damage_the_page() {
    let d = tempfile::tempdir().unwrap();
    for typed in [true, false] {
        let mut a = Pdf::new("Bozuk", 2);
        let page = a.pages[0];
        a.annot(0, dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("x"), "Parent" => page });
        if !typed {
            a.page(0).remove(b"Type");
        }
        let a = a.save(d.path(), "a.pdf");
        let (doc, ..) = single(&[&a], &all(0, 2));
        let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
        assert!(!page.has(b"Kids") && page.has(b"Contents"));
        let boxes = annots(&doc, 0);
        assert_eq!(boxes.len(), 1);
        assert!(!boxes[0].has(b"Parent"), "{typed}");
    }
}

/// Kurala aykırı ama okuyucuların açtığı alanlar: üstü sayılan kutunun çocuk listesi yok, yazı biçimi
/// dizgi yerine ad olarak yazılmış.
#[test]
fn odd_fields_are_carried_as_they_are() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Tuhaf", 1);
    let font = a.font;
    let up = a.annot(
        0,
        dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("x"), "DA" => "Helv 12 Tf 0 g" },
    );
    a.annot(0, dictionary! { "Subtype" => "Widget", "Parent" => up });
    a.root.set(
        "AcroForm",
        dictionary! {
            "Fields" => vec![up.into()],
            "DR" => dictionary! { "Font" => dictionary! { "Helv" => font } },
        },
    );
    let a = a.save(d.path(), "a.pdf");
    let (doc, ..) = single(&[&a], &all(0, 1));
    let boxes = annots(&doc, 0);
    assert!(!boxes[0].has(b"Kids"));
    assert_eq!(dict(&doc, boxes[1], "Parent"), boxes[0]);
    assert_eq!(
        boxes[0].get(b"DA").unwrap().as_name().unwrap(),
        b"Helv 12 Tf 0 g"
    );
    let form = dict(&doc, catalog(&doc), "AcroForm");
    assert!(dict(&doc, dict(&doc, form, "DR"), "Font").has(b"Helv"));
}

/// Formun listesinde alanın kendisi değil kutuları yazılı (seçenek düğmelerinde görülüyor): alan üst
/// düğümden bulunur, adı ve seçili değeri kaybolmaz, eş adlısıyla birleşmez.
#[test]
fn a_form_that_lists_the_boxes_instead_of_their_field_keeps_the_field() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Kutular", 1);
    let field = a.doc.new_object_id();
    let boxes: Vec<Object> = ["bir", "iki", "listesiz"]
        .iter()
        .map(|on| {
            let look = dictionary! { "Subtype" => "Widget", "Parent" => field, "AS" => *on };
            a.annot(0, look).into()
        })
        .collect();
    let radio = dictionary! {
        "FT" => "Btn", "Ff" => 49152, "T" => text_string("secim"), "V" => "bir",
        "Kids" => boxes[..2].to_vec(),
    };
    a.doc.objects.insert(field, radio.into());
    a.root
        .set("AcroForm", dictionary! { "Fields" => boxes.clone() });
    let a = a.save(d.path(), "a.pdf");
    let (doc, ..) = single(&[&a, &a], &[at(0, 0), at(1, 0)]);
    let all = fields(&doc);
    let names: Vec<&str> = all.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["secim", "secim_2"]);
    for (page, (_, f)) in all.iter().enumerate() {
        assert_eq!(f.get(b"V").unwrap(), &"bir".into());
        // Listede olup alanın kendi çocuk listesinde unutulan kutu da ona bağlanır.
        assert_eq!(array(&doc, f, "Kids").len(), 3);
        for b in annots(&doc, page) {
            assert_eq!(dict(&doc, b, "Parent"), *f);
        }
    }
}

/// Alan listesi boş ya da bozuk formda okuyucular alanları sayfalardaki kutulardan bulur: form ayakta
/// kalır, alanları listeye yazılır. Formu hiç olmayan belgede kutulardan form uydurulmaz.
#[test]
fn a_form_with_a_broken_field_list_stays_a_form() {
    let d = tempfile::tempdir().unwrap();
    for (i, list) in [Object::Array(vec![]), "bozuk".into(), Object::Null]
        .iter()
        .enumerate()
    {
        let mut a = Pdf::new("Liste", 1);
        a.annot(
            0,
            dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("ad"), "V" => text_string("Ayşe") },
        );
        if !list.is_null() {
            a.root.set(
                "AcroForm",
                dictionary! {
                    "Fields" => list.clone(), "NeedAppearances" => true,
                    "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
                },
            );
        }
        let a = a.save(d.path(), &format!("{i}.pdf"));
        let (doc, ..) = single(&[&a, &a], &[at(0, 0), at(1, 0)]);
        assert_eq!(annots(&doc, 0).len(), 1);
        if list.is_null() {
            assert!(!catalog(&doc).has(b"AcroForm"));
            continue;
        }
        let names: Vec<String> = fields(&doc).into_iter().map(|f| f.0).collect();
        assert_eq!(names, ["ad", "ad_2"]);
        let form = dict(&doc, catalog(&doc), "AcroForm");
        assert_eq!(form.get(b"NeedAppearances").unwrap(), &true.into());
        assert!(form.has(b"DA"));
    }
}

/// Kutusu olmayan alan ve belgenin betikleri yalnızca anlamları sürüyorsa gelir; XFA hiç gelmez.
#[test]
fn hidden_fields_and_scripts_come_only_with_the_whole_form() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Betik", 2);
    let shown = a.annot(
        0,
        dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("ad") },
    );
    let hidden = a.add(
        dictionary! { "FT" => "Tx", "T" => text_string("gizli"), "V" => text_string("deger") },
    );
    let xfa = a.add(stream(dictionary! {}, b"<xfa-tanimi/>".to_vec()));
    a.root.set(
        "AcroForm",
        dictionary! { "Fields" => vec![shown.into(), hidden.into()], "XFA" => xfa },
    );
    let script = dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("ortak()") };
    a.root.set(
        "Names",
        dictionary! { "JavaScript" => dictionary! { "Names" => vec![text_string("ortak"), script.into()] } },
    );
    // Açılışta çalışan betik ve kapanış tetikleyicisi.
    let start = dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("basla()") };
    a.root.set("OpenAction", start.clone());
    a.root.set("AA", dictionary! { "WC" => start });
    let a = a.save(d.path(), "a.pdf");
    let b = Pdf::new("Duz", 1).save(d.path(), "b.pdf");
    let names = |doc: &Document| -> Vec<String> { fields(doc).into_iter().map(|f| f.0).collect() };

    // Bütün belge; ilk sayfası bir kez daha: gizli alan iki kez yazılmaz.
    let (doc, notes, _) = single(&[&a], &[at(0, 0), at(0, 1), at(0, 0)]);
    assert_eq!(names(&doc), ["ad", "gizli", "ad_2"]);
    assert!(dict(&doc, catalog(&doc), "Names").has(b"JavaScript"));
    assert!(catalog(&doc).has(b"OpenAction") && catalog(&doc).has(b"AA"));
    assert_eq!(notes, ["formScripts"]);
    assert!(!mentions(&doc, "XFA") && !mentions(&doc, "xfa-tanimi"));

    // Alansız sayfa betikleri, başka belgeyle birleşen form da ortak betikleri taşımaz.
    let (doc, notes, _) = single(&[&a], &[at(0, 1)]);
    assert!(!catalog(&doc).has(b"Names") && !catalog(&doc).has(b"AcroForm"));
    assert!(!mentions(&doc, "basla()"));
    assert!(notes.is_empty());
    let (doc, ..) = single(&[&a, &b], &[at(0, 0), at(1, 0)]);
    assert_eq!(names(&doc), ["ad"]);
    assert!(!mentions(&doc, "ortak()"));
}

/// İlk formun genel hizası, hiza yazmayan öteki formun alanlarına bulaşmaz.
#[test]
fn a_form_keeps_its_own_alignment_next_to_another() {
    let d = tempfile::tempdir().unwrap();
    let make = |name: &str, q: Option<i64>| {
        let mut a = Pdf::new(name, 1);
        let field = dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string(name) };
        let field = a.annot(0, field);
        let mut form = dictionary! { "Fields" => vec![field.into()] };
        if let Some(q) = q {
            form.set("Q", q);
        }
        a.root.set("AcroForm", form);
        a.save(d.path(), &format!("{name}.pdf"))
    };
    let (right, plain) = (make("sag", Some(2)), make("duz", None));
    for order in [[&right, &plain], [&plain, &right]] {
        let (doc, ..) = single(&order, &[at(0, 0), at(1, 0)]);
        let form = dict(&doc, catalog(&doc), "AcroForm");
        let q = |f: &Dictionary| {
            f.get(b"Q")
                .or(form.get(b"Q"))
                .map_or(0, |q| q.as_i64().unwrap())
        };
        let got: Vec<(String, i64)> = fields(&doc).into_iter().map(|(n, f)| (n, q(f))).collect();
        let want = |n: &str| (n.to_string(), if n == "sag" { 2 } else { 0 });
        let names = order.map(|p| p.file_stem().unwrap().to_str().unwrap().to_string());
        assert_eq!(got, names.map(|n| want(&n)));
    }
}

/// Yinelenen sayfanın alanları yeni ad alır; eski adı kullanan betik (akışta yazılı olsa da) onlarla gelmez.
#[test]
fn a_repeated_page_does_not_carry_scripts_about_the_first_copy() {
    let d = tempfile::tempdir().unwrap();
    for in_stream in [false, true] {
        let mut a = Pdf::new("Betik", 1);
        let script = b"event.value = this.getField(\"ad\").value".to_vec();
        let script: Object = if in_stream {
            a.add(stream(dictionary! {}, script)).into()
        } else {
            Object::string_literal(script)
        };
        let calc = dictionary! { "C" => dictionary! { "S" => "JavaScript", "JS" => script } };
        let field = dictionary! {
            "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("ad"), "AA" => calc,
        };
        let field = a.annot(0, field);
        a.root
            .set("AcroForm", dictionary! { "Fields" => vec![field.into()] });
        let a = a.save(d.path(), "a.pdf");
        let (doc, notes, _) = single(&[&a], &[at(0, 0), at(0, 0)]);
        let f = fields(&doc);
        assert_eq!((f[0].0.as_str(), f[1].0.as_str()), ("ad", "ad_2"));
        assert!(f[0].1.has(b"AA") && !f[1].1.has(b"AA"), "{in_stream}");
        assert_eq!(notes, ["formScripts"]);
    }
}

/// Dinamik XFA formunda sayfa yalnızca "bekleyin" yazan bir kapaktır, asıl form Adobe Reader'ın çizdiği
/// veridedir: ondan yapılan dosya bomboş olurdu.
#[test]
fn a_form_that_only_adobe_reader_can_show_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let make = |name: &str, dynamic: bool, field: bool| {
        let mut a = Pdf::new(name, 1);
        let xfa = a.add(stream(dictionary! {}, b"<xfa-tanimi/>".to_vec()));
        let mut form = dictionary! { "Fields" => Object::Array(vec![]), "XFA" => xfa };
        if field {
            let f = dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("ad") };
            let f = a.annot(0, f);
            form.set("Fields", vec![f.into()]);
        }
        a.root.set("AcroForm", form);
        a.root.set("NeedsRendering", dynamic);
        a.save(d.path(), &format!("{name}.pdf"))
    };
    let (cover, plain) = (make("Kapak", true, false), make("Duz", false, false));
    assert_eq!(info(&cover), Err(ConvertError::AdobeForm));
    for pages in [vec![at(0, 0)], vec![at(1, 0), at(0, 0)]] {
        let r = run_with(&[&cover, &plain], &pages, Mode::Single, &Options::default());
        assert_eq!(r, Err(ConvertError::AdobeForm));
    }
    // Sayfası gerçek olan formda XFA'nın düştüğü, alan bulunmasa da söylenir.
    for field in [false, true] {
        let a = make("Sabit", false, field);
        let (doc, notes, _) = single(&[&a], &all(0, 1));
        assert_eq!(texts(&doc), ["Sabit 1"]);
        assert_eq!(notes, ["formScripts"], "{field}");
    }
}

/// Belgenin geneline ait betik düşüyorsa ve sayfalarda alan varsa bildirilir; düşmüyorsa bildirilmez.
#[test]
fn lost_document_scripts_are_reported_when_a_form_stays() {
    let d = tempfile::tempdir().unwrap();
    let make = |name: &str, opening: bool| {
        let mut a = Pdf::new(name, 2);
        let field = dictionary! { "Subtype" => "Widget", "FT" => "Tx", "T" => text_string("ad") };
        let field = a.annot(0, field);
        let form = dictionary! { "Fields" => vec![field.into()] };
        a.root.set("AcroForm", form);
        let script = dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("ortak()") };
        if opening {
            a.root.set("OpenAction", script);
        } else {
            let list = dictionary! { "Names" => vec![text_string("ortak"), script.into()] };
            a.root.set("Names", dictionary! { "JavaScript" => list });
        }
        a.save(d.path(), &format!("{name}.pdf"))
    };
    let (shared, opening) = (make("ortak", false), make("acilis", true));
    let plain = Pdf::new("Duz", 1).save(d.path(), "duz.pdf");
    let run = |sources: &[&PathBuf], pages: &[PageRef]| {
        let (doc, notes, _) = single(sources, pages);
        (mentions(&doc, "ortak()"), notes)
    };
    let lost = (false, vec!["formScripts"]);
    // Düz sayfanın yinelenmesi formun betiklerini düşürmez.
    let again = [at(0, 0), at(0, 1), at(0, 1)];
    assert_eq!(run(&[&shared], &again), (true, vec![]));
    assert_eq!(run(&[&shared], &[at(0, 0)]), (true, vec![]));
    assert_eq!(run(&[&shared, &plain], &[at(0, 0), at(1, 0)]), lost);
    assert_eq!(run(&[&opening], &all(0, 2)), (true, vec![]));
    assert_eq!(run(&[&opening], &[at(0, 0)]), lost);
    // Formsuz sayfanın betiklere ihtiyacı yoktur.
    assert_eq!(
        run(&[&shared, &plain], &[at(0, 1), at(1, 0)]),
        (false, vec![])
    );
    assert_eq!(run(&[&opening], &[at(0, 1)]), (false, vec![]));
}

// ------------------------------------------------------------ iddialar: imza, PDF/A, etiketler

fn signed(dir: &Path) -> PathBuf {
    let mut a = Pdf::new("Imza", 2);
    let look = a.add(stream(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => nums(&[0, 0, 100, 30]),
        },
        b"0.8 0.1 0.1 rg 0 0 100 30 re f".to_vec(),
    ));
    let sig = a.add(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "ByteRange" => nums(&[0, 9, 20, 30]),
        "Contents" => Object::string_literal("imza-baytlari"), "Name" => text_string("Ayşe Yılmaz"),
    });
    let field = a.annot(
        0,
        dictionary! {
            "Subtype" => "Widget", "FT" => "Sig", "T" => text_string("Imza1"), "V" => sig, "F" => 132,
            "AP" => dictionary! { "N" => look },
        },
    );
    // Görünmez imza ve henüz imzalanmamış boş alan.
    let hidden = a.annot(
        1,
        dictionary! {
            "Subtype" => "Widget", "FT" => "Sig", "T" => text_string("Gizli"), "V" => sig,
            "Rect" => nums(&[0, 0, 0, 0]),
        },
    );
    let empty = a.annot(
        1,
        dictionary! { "Subtype" => "Widget", "FT" => "Sig", "T" => text_string("Bos") },
    );
    a.root.set(
        "AcroForm",
        dictionary! { "Fields" => vec![field.into(), hidden.into(), empty.into()], "SigFlags" => 3 },
    );
    a.root.set("Perms", dictionary! { "DocMDP" => sig });
    a.save(dir, "imza.pdf")
}

#[test]
fn a_signed_file_is_announced_and_never_looks_signed_afterwards() {
    let d = tempfile::tempdir().unwrap();
    let a = signed(d.path());
    assert!(info(&a).unwrap().signed);
    let look = thumbs(&a);
    let (doc, notes, file) = single(&[&a], &all(0, 2));
    assert_eq!(notes, ["signature"]);
    assert!(!info(&file).unwrap().signed);
    for gone in [
        "ByteRange",
        "imza-baytlari",
        "SigFlags",
        "Perms",
        "DocMDP",
        "Imza1",
    ] {
        assert!(!mentions(&doc, gone), "{gone}");
    }
    // Görüntüsü sayfada kalır, ama kilitli bir damga olarak.
    let kept = annots(&doc, 0);
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0].get(b"Subtype").unwrap().as_name().unwrap(),
        b"Stamp"
    );
    assert!(!kept[0].has(b"FT") && !kept[0].has(b"V") && !kept[0].has(b"T"));
    // Yazdırılır (4); salt okunur (64), yeri (128) ve içeriği (512) kilitli.
    assert_eq!(kept[0].get(b"F").unwrap(), &(4 | 64 | 128 | 512).into());
    assert_eq!(thumbs(&file), look);
    // Boş imza alanı imzalanabilir kalır.
    let f = fields(&doc);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].0, "Bos");
}

/// İmza bütün belgeyi kapsar: kutusunun bulunmadığı sayfa ya da hiç kutusu olmayan imza da bildirilir.
#[test]
fn a_signature_without_a_box_on_the_kept_pages_is_reported_too() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Imza", 2);
    let sig = a.add(dictionary! { "Type" => "Sig", "Contents" => Object::string_literal("x") });
    let field = a.add(dictionary! { "FT" => "Sig", "T" => text_string("Kutusuz"), "V" => sig });
    let form = dictionary! { "Fields" => vec![field.into()], "SigFlags" => 3 };
    a.root.set("AcroForm", form);
    let a = a.save(d.path(), "a.pdf");
    assert!(info(&a).unwrap().signed);
    for pages in [all(0, 2), vec![at(0, 1)]] {
        let (doc, notes, _) = single(&[&a], &pages);
        assert_eq!(notes, ["signature"]);
        assert!(!catalog(&doc).has(b"AcroForm") && !mentions(&doc, "Kutusuz"));
    }
}

/// Etiketli, PDF/A ve PDF/UA olduğunu söyleyen belge: her sayfada bir paragraf, 2. sayfada bir tablo
/// satırı (ortadaki hücresi boş).
fn tagged(dir: &Path, name: &str) -> PathBuf {
    tagged_as(dir, name, "P")
}

/// `role`: belgenin kendi "Metin" etiketinin hangi ölçünlü etiket sayıldığı.
fn tagged_as(dir: &Path, name: &str, role: &str) -> PathBuf {
    let mut a = Pdf::new(name, 3);
    let p = a.pages.clone();
    let root = a.doc.new_object_id();
    let top = a.doc.new_object_id();
    let mut kids = vec![];
    for (i, &page) in p.iter().enumerate() {
        let c = format!(
            "/P <</MCID 0>> BDC BT /F1 9 Tf ({name} {}) Tj ET EMC",
            i + 1
        );
        let c = a.add(stream(Dictionary::new(), c.into_bytes()));
        a.page(i).set("Contents", c);
        a.page(i).set("StructParents", i as i64);
        a.page(i).set("Tabs", "S");
        kids.push(a.add(dictionary! { "Type" => "StructElem", "S" => "Metin", "P" => top, "Pg" => page, "K" => 0 }).into());
    }
    let row = a.doc.new_object_id();
    let cells: Vec<Object> = [Some(1), None, Some(2)]
        .iter()
        .map(|m| {
            let mut c = dictionary! { "Type" => "StructElem", "S" => "TD", "P" => row };
            if let Some(m) = m {
                c.set("Pg", p[1]);
                c.set("K", *m);
            } else {
                c.set("ID", Object::string_literal("bos-hucre"));
            }
            a.add(c).into()
        })
        .collect();
    a.doc.objects.insert(
        row,
        dictionary! { "Type" => "StructElem", "S" => "TR", "P" => top, "K" => cells }.into(),
    );
    kids.push(row.into());
    a.doc.objects.insert(
        top,
        dictionary! { "Type" => "StructElem", "S" => "Document", "P" => root, "K" => kids }.into(),
    );
    a.doc.objects.insert(
        root,
        dictionary! { "Type" => "StructTreeRoot", "K" => top, "RoleMap" => dictionary! { "Metin" => role } }.into(),
    );
    a.root.set("StructTreeRoot", root);
    a.root.set("MarkInfo", dictionary! { "Marked" => true });
    a.root.set("Lang", Object::string_literal("tr-TR"));
    let xmp =
        br#"<x:xmpmeta><rdf:Description pdfaid:part="2" pdfaid:conformance="A"/></x:xmpmeta>"#;
    let xmp = a.add(stream(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        xmp.to_vec(),
    ));
    a.root.set("Metadata", xmp);
    a.save(dir, &format!("{name}.pdf"))
}

/// Etiket ağacının düz yazısı ve içerikten öğeye dönüş tablosunun tutarlılığı.
fn tree(doc: &Document) -> String {
    fn walk(doc: &Document, o: &Object, out: &mut String) {
        match doc.dereference(o).unwrap().1 {
            Object::Array(a) => a.iter().for_each(|o| walk(doc, o, out)),
            Object::Integer(n) => out.push_str(&format!("{n} ")),
            Object::Dictionary(d) if d.has(b"S") => {
                out.push_str(&String::from_utf8_lossy(
                    d.get(b"S").unwrap().as_name().unwrap(),
                ));
                out.push('(');
                if let Ok(k) = d.get(b"K") {
                    walk(doc, k, out);
                }
                out.push(')');
            }
            _ => {}
        }
    }
    let root = dict(doc, catalog(doc), "StructTreeRoot");
    let nums = array(doc, dict(doc, root, "ParentTree"), "Nums");
    let lookup = |n: i64| {
        nums.chunks(2)
            .find(|c| c[0].as_i64().unwrap() == n)
            .map(|c| &c[1])
    };
    for id in page_ids(doc) {
        let Ok(n) = doc.get_dictionary(id).unwrap().get(b"StructParents") else {
            continue;
        };
        for (mark, e) in lookup(n.as_i64().unwrap())
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let e = doc.get_dictionary(e.as_reference().unwrap()).unwrap();
            assert_eq!(e.get(b"Pg").unwrap().as_reference().unwrap(), id);
            assert_eq!(e.get(b"K").unwrap().as_i64().unwrap(), mark as i64);
        }
    }
    let mut out = String::new();
    walk(doc, root.get(b"K").unwrap(), &mut out);
    out
}

#[test]
fn tags_survive_for_the_kept_pages_but_claims_only_while_true() {
    let d = tempfile::tempdir().unwrap();
    let a = tagged(d.path(), "Etiket");
    let (doc, notes, _) = single(&[&a], &all(0, 3));
    assert_eq!(
        tree(&doc),
        "Document(Metin(0 )Metin(0 )Metin(0 )TR(TD(1 )TD()TD(2 )))"
    );
    assert!(catalog(&doc).has(b"MarkInfo"));
    assert_eq!(notes, ["conformance"]);
    assert!(!catalog(&doc).has(b"Metadata") && !mentions(&doc, "pdfaid"));

    let (doc, ..) = single(&[&a], &[at(0, 1)]);
    assert_eq!(tree(&doc), "Document(Metin(0 )TR(TD(1 )TD()TD(2 )))");
    let (doc, ..) = single(&[&a], &[at(0, 2)]);
    assert_eq!(tree(&doc), "Document(Metin(0 ))");
    assert_eq!(text(&doc, catalog(&doc), "Lang"), "tr-TR");

    // Kendisi gibi etiketli belgeyle birleşince etiketli kalır; hücre kimlikleri ayrışır.
    let b = tagged(d.path(), "Oteki");
    let mut pages = all(0, 3);
    pages.extend(all(1, 3));
    let (doc, ..) = single(&[&a, &b], &pages);
    let one = "Document(Metin(0 )Metin(0 )Metin(0 )TR(TD(1 )TD()TD(2 )))";
    assert_eq!(tree(&doc), format!("{one}{one}"));
    assert!(catalog(&doc).has(b"MarkInfo"));
    let ids = array(
        &doc,
        dict(&doc, dict(&doc, catalog(&doc), "StructTreeRoot"), "IDTree"),
        "Names",
    );
    let ids: Vec<&[u8]> = ids.iter().step_by(2).map(|i| i.as_str().unwrap()).collect();
    assert_eq!(ids, [&b"bos-hucre"[..], b"bos-hucre_2"]);

    // Aynı ada başka anlam veren belgenin etiketi yeniden adlandırılır.
    let c = tagged_as(d.path(), "Baslik", "H1");
    let (doc, ..) = single(&[&a, &c], &[at(0, 0), at(1, 0)]);
    assert_eq!(tree(&doc), "Document(Metin(0 ))Document(Metin_2(0 ))");
    let root = dict(&doc, catalog(&doc), "StructTreeRoot");
    assert_eq!(
        dict(&doc, root, "RoleMap"),
        &dictionary! { "Metin" => "P", "Metin_2" => "H1" }
    );

    // Etiketsiz belgeyle birleşince "etiketli" denmez; etiketi olmayan sayfa "etiket sırasıyla
    // gez" demez.
    let mut plain = Pdf::new("Duz", 1);
    plain.page(0).set("Tabs", "S");
    let plain = plain.save(d.path(), "duz.pdf");
    let (doc, ..) = single(&[&plain], &all(0, 1));
    assert!(!mentions(&doc, "Tabs"));
    let mut pages = all(0, 3);
    pages.push(at(1, 0));
    let (doc, ..) = single(&[&a, &plain], &pages);
    assert_eq!(tree(&doc), one);
    assert!(!catalog(&doc).has(b"MarkInfo") && !catalog(&doc).has(b"Lang"));
}

/// Ölçünlü bir etikete kendi içinde başka anlam veren belge, birlikte yazılan belgenin aynı adlı
/// etiketlerini değiştirmez; kendi etiketlerinin anlamı da (zincirleme yazılsa bile) aynı kalır.
#[test]
fn a_redefined_standard_tag_does_not_reach_the_other_file() {
    let d = tempfile::tempdir().unwrap();
    let plain = tagged(d.path(), "Etiket");
    let odd = tagged(d.path(), "Oteki");
    let mut doc = Document::load(&odd).unwrap();
    let root = catalog(&doc).get(b"StructTreeRoot").unwrap();
    let root = root.as_reference().unwrap();
    // "Title" yalnızca yeni ölçünlüde (PDF 2.0) var: eski okuyuculara karşılığını söyleyen satır kalır.
    let roles = dictionary! {
        "Document" => "Part", "Metin" => "Ara", "Ara" => "H2", "TR" => "Div", "Title" => "P",
    };
    let tree_root = doc.get_dictionary_mut(root).unwrap();
    tree_root.set("RoleMap", roles.clone());
    // Kendi ad alanı olan öğe ortak tabloya bakmaz.
    let space =
        dictionary! { "Type" => "Namespace", "NS" => text_string("http://iso.org/pdf2/ssn") };
    let space = doc.add_object(space);
    for o in doc.objects.values_mut() {
        if let Ok(row) = o.as_dict_mut() {
            if row.get(b"S").and_then(Object::as_name).ok() == Some(b"TR") {
                row.set("NS", space);
            }
        }
    }
    doc.save(&odd).unwrap();
    // Okuyucuların gördüğü: tablodaki karşılığı, yoksa adın kendisi.
    let seen = |doc: &Document| -> String {
        let roles = dict(doc, dict(doc, catalog(doc), "StructTreeRoot"), "RoleMap");
        let mut out = String::new();
        for part in tree(doc).split_inclusive('(') {
            let start = part.rfind([')', ' ']).map_or(0, |i| i + 1);
            let name = part[start..].trim_end_matches('(');
            let role = roles.get(name.as_bytes()).and_then(Object::as_name);
            out.push_str(&part[..start]);
            out.push_str(role.map_or(name, |r| std::str::from_utf8(r).unwrap()));
            out.push_str(if part.ends_with('(') { "(" } else { "" });
        }
        out
    };
    let one = "Document(P(0 )TR(TD(1 )TD()TD(2 )))";
    let two = "Part(H2(0 )TR(TD(1 )TD()TD(2 )))";
    let pages = [at(0, 1), at(1, 1)];
    let title = |doc: &Document| {
        let root = dict(doc, catalog(doc), "StructTreeRoot");
        dict(doc, root, "RoleMap").get(b"Title").ok().cloned()
    };
    let (doc, ..) = single(&[&plain, &odd], &pages);
    assert_eq!(seen(&doc), format!("{one}{two}"));
    assert_eq!(title(&doc), Some("P".into()));
    let (doc, ..) = single(&[&odd, &plain], &pages);
    assert_eq!(seen(&doc), format!("{two}{one}"));
    assert_eq!(title(&doc), Some("P".into()));
    // Tek belgede tablo olduğu gibi kalır.
    let (doc, ..) = single(&[&odd], &[at(0, 1)]);
    let root = dict(&doc, catalog(&doc), "StructTreeRoot");
    assert_eq!(dict(&doc, root, "RoleMap"), &roles);
    assert!(tree(&doc).starts_with("Document(Metin("));
}

// ------------------------------------------------------------ katmanlar, etiket numaraları, ekler, bilgiler

/// İlk sayfasında açık ve kapalı birer katman. `base`: durumlar "hepsi kapalı, şunlar açık" diye mi
/// yazılsın.
fn layered(dir: &Path, name: &str, base: Option<&str>) -> PathBuf {
    let mut a = Pdf::new(name, 2);
    let layer =
        |a: &mut Pdf, n: &str| a.add(dictionary! { "Type" => "OCG", "Name" => text_string(n) });
    let (shown, hidden) = (layer(&mut a, "açık"), layer(&mut a, "kapalı"));
    let c =
        b"/OC /L0 BDC 0 1 0 rg 0 0 100 100 re f EMC /OC /L1 BDC 1 0 0 rg 100 100 99 99 re f EMC";
    let c = a.add(stream(Dictionary::new(), c.to_vec()));
    let p = a.page(0);
    p.set("Contents", c);
    p.set(
        "Resources",
        dictionary! { "Properties" => dictionary! { "L0" => shown, "L1" => hidden } },
    );
    // Listede başlıklı iki öbek; ikincisinin katmanı yalnızca 2. sayfada.
    let other = layer(&mut a, "ikinci sayfa");
    a.page(1).set(
        "Resources",
        dictionary! { "Properties" => dictionary! { "L2" => other } },
    );
    let group = |name: &str, ids: &[ObjectId]| {
        let ids = ids.iter().map(|&id| id.into());
        Object::Array([text_string(name)].into_iter().chain(ids).collect())
    };
    let mut config = dictionary! {
        "Order" => vec![group("Resim", &[shown, hidden]), group("Bos", &[other])],
    };
    match base {
        Some(b) => {
            config.set("BaseState", b);
            config.set("ON", vec![shown.into()]);
        }
        None => config.set("OFF", vec![hidden.into()]),
    }
    a.root.set(
        "OCProperties",
        dictionary! { "OCGs" => vec![shown.into(), hidden.into(), other.into()], "D" => config },
    );
    a.save(dir, &format!("{name}.pdf"))
}

#[test]
fn hidden_layers_stay_hidden() {
    let d = tempfile::tempdir().unwrap();
    // Aynı durum iki yazılışla: kapalılar listesi ve "hepsi kapalı, şunlar açık".
    let a = layered(d.path(), "a", None);
    let b = layered(d.path(), "b", Some("OFF"));
    let look = [thumbs(&a).remove(0), thumbs(&b).remove(0)];
    assert_eq!(look[0], look[1]);
    let (doc, _, file) = single(&[&a, &b], &[at(0, 0), at(1, 0)]);
    let props = dict(&doc, catalog(&doc), "OCProperties");
    assert_eq!(array(&doc, props, "OCGs").len(), 4);
    assert_eq!(array(&doc, dict(&doc, props, "D"), "OFF").len(), 2);
    // Katmanı kalmayan öbek listeden düşer.
    let order = array(&doc, dict(&doc, props, "D"), "Order");
    assert_eq!(order.len(), 2);
    assert!(order.iter().all(|g| g.as_array().unwrap().len() == 3));
    assert!(!mentions(&doc, "ikinci sayfa"));
    assert_eq!(thumbs(&file), look);
    // Katmansız sayfa katman listesi taşımaz.
    let plain = Pdf::new("Duz", 1).save(d.path(), "duz.pdf");
    let (doc, ..) = single(&[&a, &plain], &[at(1, 0)]);
    assert!(!catalog(&doc).has(b"OCProperties"));
}

/// Bozuk dosyada katman listesi kendini iki kez içeriyordu: her derinlikte ikiye katlanıp belleği
/// dolduruyordu. Birbirini yüz binlerce kez gösteren listeler de bir yerde kesilir ve bildirilir.
#[test]
fn a_layer_list_that_contains_itself_ends() {
    let d = tempfile::tempdir().unwrap();
    let made = |name: &str, list: &dyn Fn(&mut Pdf, ObjectId, Object) -> Object| {
        let mut a = Pdf::new(name, 1);
        let layer = a.add(dictionary! { "Type" => "OCG", "Name" => text_string("katman") });
        a.page(0).set(
            "Resources",
            dictionary! { "Properties" => dictionary! { "L0" => layer } },
        );
        let order = a.doc.new_object_id();
        let list = list(&mut a, order, layer.into());
        a.doc.objects.insert(order, list);
        a.root.set(
            "OCProperties",
            dictionary! { "OCGs" => vec![layer.into()], "D" => dictionary! { "Order" => order } },
        );
        single(&[&a.save(d.path(), &format!("{name}.pdf"))], &[at(0, 0)])
    };
    let order = |doc: &Document| {
        let props = dict(doc, catalog(doc), "OCProperties");
        array(doc, dict(doc, props, "D"), "Order").len()
    };
    let (doc, notes, _) = made("kendi", &|_, own, layer| {
        Object::Array(vec![layer, own.into(), own.into()])
    });
    assert_eq!((order(&doc), notes), (1, vec![]));
    let (doc, notes, _) = made("ortak", &|a, _, layer| {
        let many = a.add(vec![layer; 1000]);
        Object::Array(vec![many.into(); 1000])
    });
    assert_eq!((order(&doc), notes), (200, vec!["damaged"]));
}

/// Okuma yönü sayfa sırasını ve (Chrome'da) kopyalanan metnin sırasını değiştirir: sağdan sola yazılmış
/// belgeninki yanındaki soldan sağa belgeye bulaşmaz.
#[test]
fn a_reading_direction_is_kept_only_when_all_files_share_it() {
    let d = tempfile::tempdir().unwrap();
    let make = |name: &str, way: Option<&str>| {
        let mut a = Pdf::new(name, 2);
        let mut prefs = dictionary! { "CenterWindow" => true };
        if let Some(way) = way {
            prefs.set("Direction", way);
        }
        a.root.set("ViewerPreferences", prefs);
        a.save(d.path(), &format!("{name}.pdf"))
    };
    let (arabic, hebrew) = (make("a", Some("R2L")), make("b", Some("R2L")));
    let (turkish, english) = (make("c", None), make("d", Some("L2R")));
    let way = |sources: &[&PathBuf], pages: &[PageRef]| {
        let (doc, ..) = single(sources, pages);
        let prefs = dict(&doc, catalog(&doc), "ViewerPreferences");
        assert!(prefs.has(b"CenterWindow"));
        prefs
            .get(b"Direction")
            .ok()
            .map(|w| w.as_name().unwrap().to_vec())
    };
    let r2l = Some(b"R2L".to_vec());
    assert_eq!(way(&[&arabic], &[at(0, 1)]), r2l);
    assert_eq!(way(&[&arabic, &hebrew], &[at(0, 0), at(1, 0)]), r2l);
    for other in [&turkish, &english] {
        assert_ne!(way(&[&arabic, other], &[at(0, 0), at(1, 0)]), r2l);
        assert_ne!(way(&[other, &arabic], &[at(0, 0), at(1, 0)]), r2l);
    }
    assert_eq!(
        way(
            &[&arabic, &hebrew, &turkish],
            &[at(0, 0), at(1, 0), at(2, 0)]
        ),
        None
    );
}

#[test]
fn page_numbers_shown_by_viewers_are_kept() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Kitap", 6);
    a.root.set(
        "PageLabels",
        dictionary! { "Nums" => vec![
            0.into(), dictionary! { "S" => "r" }.into(),
            2.into(), dictionary! { "S" => "D", "St" => 1 }.into(),
        ] },
    );
    let a = a.save(d.path(), "a.pdf");
    let b = Pdf::new("Ek", 2).save(d.path(), "b.pdf");
    // ii, 1, 3, 4, sonra ekin 1. sayfası.
    let pages = [at(0, 1), at(0, 2), at(0, 4), at(0, 5), at(1, 0)];
    let (doc, ..) = single(&[&a, &b], &pages);
    let nums = array(&doc, dict(&doc, catalog(&doc), "PageLabels"), "Nums");
    let runs: Vec<(i64, &[u8], i64)> = nums
        .chunks(2)
        .map(|c| {
            let d = c[1].as_dict().unwrap();
            let start = d.get(b"St").and_then(Object::as_i64).unwrap_or(1);
            (
                c[0].as_i64().unwrap(),
                d.get(b"S").unwrap().as_name().unwrap(),
                start,
            )
        })
        .collect();
    assert_eq!(
        runs,
        [(0, &b"r"[..], 2), (1, b"D", 1), (2, b"D", 3), (4, b"D", 1)]
    );
    let (doc, ..) = single(&[&b], &all(0, 2));
    assert!(!catalog(&doc).has(b"PageLabels"));
}

#[test]
fn attached_files_follow_a_whole_document_and_are_reported_otherwise() {
    let d = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let mut a = Pdf::new(name, 2);
        let data = a.add(stream(
            dictionary! { "Type" => "EmbeddedFile" },
            format!("ek {name}").into_bytes(),
        ));
        let spec = a.add(dictionary! {
            "Type" => "Filespec", "F" => Object::string_literal("ek.txt"), "EF" => dictionary! { "F" => data },
        });
        a.root.set(
            "Names",
            dictionary! { "EmbeddedFiles" => dictionary! { "Names" => vec![text_string("ek.txt"), spec.into()] } },
        );
        a.root.set("PageMode", "UseAttachments");
        a.save(d.path(), &format!("{name}.pdf"))
    };
    let (a, b) = (make("a"), make("b"));
    let mut pages = all(0, 2);
    pages.extend(all(1, 2));
    let (doc, notes, _) = single(&[&a, &b], &pages);
    let files = dict(&doc, dict(&doc, catalog(&doc), "Names"), "EmbeddedFiles");
    let list: Vec<String> = array(&doc, files, "Names")
        .iter()
        .step_by(2)
        .map(|n| decode_text_string(n).unwrap())
        .collect();
    assert_eq!(list, ["ek.txt", "ek.txt (2)"]);
    assert!(notes.is_empty() && catalog(&doc).has(b"PageMode"));
    let (doc, notes, _) = single(&[&a], &[at(0, 1)]);
    assert!(!catalog(&doc).has(b"Names"));
    assert_eq!(notes, ["attachments"]);
    // Boş kalan ekler ya da katmanlar bölmesi açılışta istenmez.
    assert!(!catalog(&doc).has(b"PageMode"));
    let mut plain = Pdf::new("Duz", 1);
    plain.root.set("PageMode", "UseOC");
    let plain = plain.save(d.path(), "duz.pdf");
    assert!(!catalog(&single(&[&plain], &all(0, 1)).0).has(b"PageMode"));
}

/// E-faturalarda (ZUGFeRD, Factur-X) faturanın verisi belgeye "bağlı dosya"dır (`AF`).
#[test]
fn files_the_document_is_tied_to_stay_tied() {
    let d = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let mut a = Pdf::new(name, 2);
        let mut file = |n: &str| {
            let data = dictionary! { "Type" => "EmbeddedFile" };
            let data = a.add(stream(data, format!("{name} {n}").into_bytes()));
            a.add(dictionary! {
                "Type" => "Filespec", "UF" => text_string(n), "AFRelationship" => "Data",
                "EF" => dictionary! { "F" => data },
            })
        };
        // İkincisi yalnızca bağlı dosyalarda yazılı.
        let (listed, loose) = (file("fatura.xml"), file("ek.csv"));
        let names = vec![text_string("fatura.xml"), listed.into()];
        a.root.set(
            "Names",
            dictionary! { "EmbeddedFiles" => dictionary! { "Names" => names } },
        );
        a.root.set("AF", vec![listed.into(), loose.into()]);
        a.save(d.path(), &format!("{name}.pdf"))
    };
    let (a, b) = (make("a"), make("b"));
    let list = |doc: &Document| -> Vec<(String, Object)> {
        let files = dict(doc, dict(doc, catalog(doc), "Names"), "EmbeddedFiles");
        let pairs = array(doc, files, "Names").chunks(2);
        pairs
            .map(|p| (decode_text_string(&p[0]).unwrap(), p[1].clone()))
            .collect()
    };
    let names = |doc: &Document| list(doc).into_iter().map(|f| f.0).collect::<Vec<_>>();
    let (doc, notes, _) = single(&[&a], &all(0, 2));
    let files = list(&doc);
    assert_eq!(names(&doc), ["ek.csv", "fatura.xml"]);
    let tied = array(&doc, catalog(&doc), "AF");
    assert_eq!(tied, &[files[1].1.clone(), files[0].1.clone()]);
    assert!(notes.is_empty());
    // Birleştirilen belge, içindekilerden birinin faturası değildir; dosyalar yine ektedir.
    let mut pages = all(0, 2);
    pages.extend(all(1, 2));
    let (doc, notes, _) = single(&[&a, &b], &pages);
    assert_eq!(
        names(&doc),
        ["ek.csv", "ek.csv (2)", "fatura.xml", "fatura.xml (2)"]
    );
    assert!(!catalog(&doc).has(b"AF") && notes.is_empty());
    let (doc, notes, _) = single(&[&a], &[at(0, 0)]);
    assert!(!catalog(&doc).has(b"AF") && !catalog(&doc).has(b"Names"));
    assert_eq!(notes, ["attachments"]);
}

/// Birkaç kilobaytlık dosyaya sığan on binlerce aynı adlı ek, işi dakikalarca oyalamaz.
#[test]
fn thousands_of_equal_attachment_names_do_not_stall_the_job() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Ek", 1);
    let spec = a.add(dictionary! { "Type" => "Filespec", "F" => Object::string_literal("a") });
    let names: Vec<Object> = (0..30_000)
        .flat_map(|_| [text_string("a"), spec.into()])
        .collect();
    a.root.set(
        "Names",
        dictionary! { "EmbeddedFiles" => dictionary! { "Names" => names } },
    );
    let a = a.save(d.path(), "a.pdf");
    let started = std::time::Instant::now();
    let (doc, ..) = single(&[&a], &all(0, 1));
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    let files = dict(&doc, dict(&doc, catalog(&doc), "Names"), "EmbeddedFiles");
    assert_eq!(array(&doc, files, "Names").len(), 60_000);
}

#[test]
fn document_information_is_left_out_unless_asked() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Bilgi", 1);
    let who = a.add(
        dictionary! { "Author" => text_string("Ayşe Yılmaz"), "Producer" => text_string("Yazici") },
    );
    a.doc.trailer.set("Info", who);
    let xmp = b"<x:xmpmeta><dc:creator>Ay\xc5\x9fe</dc:creator></x:xmpmeta>".to_vec();
    let xmp = a.add(stream(dictionary! { "Type" => "Metadata" }, xmp));
    a.root.set("Metadata", xmp);
    let private = a.add(dictionary! { "Private" => text_string("uygulama verisi") });
    a.page(0).set("PieceInfo", dictionary! { "Uyg" => private });
    a.page(0)
        .set("LastModified", Object::string_literal("D:20260101"));
    // Konumu yazılı bir fotoğraf.
    let mut jpeg = std::io::Cursor::new(vec![]);
    image::RgbImage::from_pixel(16, 16, image::Rgb([90, 120, 30]))
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let mut jpeg = jpeg.into_inner();
    let place = b"\xff\xe1\0\x15Exif\0\0gizli-konum\0\0";
    jpeg.splice(2..2, place.iter().copied());
    let photo = a.add(stream(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 16, "Height" => 16,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        jpeg,
    ));
    a.page(0).set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im0" => photo } },
    );
    let has_place = |doc: &Document| {
        let streams = doc.objects.values().filter_map(|o| o.as_stream().ok());
        let mut photos = streams.filter(|s| s.content.starts_with(b"\xff\xd8"));
        let photo = &photos.next().unwrap().content;
        photo.windows(11).any(|w| w == b"gizli-konum")
    };
    let a = a.save(d.path(), "a.pdf");
    let (doc, ..) = single(&[&a], &all(0, 1));
    assert!(!doc.trailer.has(b"Info") && !catalog(&doc).has(b"Metadata"));
    assert!(!mentions(&doc, "uygulama") && !mentions(&doc, "LastModified"));
    assert!(!has_place(&doc));
    let keep = Options {
        keep_metadata: true,
        ..Options::default()
    };
    let out = run_with(&[&a], &all(0, 1), Mode::Single, &keep).unwrap();
    let doc = Document::load(&out.files[0]).unwrap();
    let who = doc
        .get_dictionary(doc.trailer.get(b"Info").unwrap().as_reference().unwrap())
        .unwrap();
    assert_eq!(text(&doc, who, "Author"), "Ayşe Yılmaz");
    assert!(mentions(&doc, "PieceInfo") && has_place(&doc));
    assert!(catalog(&doc).has(b"Metadata"));

    // Birleştirilen belgenin XMP'si içindekilerden birininki olamaz.
    let b = Pdf::new("Duz", 1).save(d.path(), "b.pdf");
    let pages = [at(0, 0), at(1, 0)];
    let out = run_with(&[&a, &b], &pages, Mode::Single, &keep).unwrap();
    let doc = Document::load(&out.files[0]).unwrap();
    assert!(doc.trailer.has(b"Info") && !catalog(&doc).has(b"Metadata"));
}

/// Baskı ölçünlüğü PDF/X, belge bilgilerinde yazılıdır; bilgiler taşınsa da iddia taşınmaz.
#[test]
fn a_print_standard_is_not_claimed_afterwards() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Baski", 1);
    let info = a.add(dictionary! {
        "Title" => text_string("Afiş"),
        "GTS_PDFXVersion" => Object::string_literal("PDF/X-1:2001"),
        "GTS_PDFXConformance" => Object::string_literal("PDF/X-1a:2001"),
    });
    a.doc.trailer.set("Info", info);
    let a = a.save(d.path(), "a.pdf");
    let keep = Options {
        keep_metadata: true,
        ..Options::default()
    };
    for opts in [Options::default(), keep] {
        let out = run_with(&[&a], &all(0, 1), Mode::Single, &opts).unwrap();
        assert_eq!(out.notes, ["conformance"]);
        let doc = Document::load(&out.files[0]).unwrap();
        assert!(!mentions(&doc, "PDF/X"));
        assert_eq!(doc.trailer.has(b"Info"), opts.keep_metadata);
    }
}

// ------------------------------------------------------------ dosyalar

#[test]
fn every_page_can_go_to_its_own_file() {
    let d = tempfile::tempdir().unwrap();
    let a = Pdf::new("Bir", 2).save(d.path(), "rapor.pdf");
    let b = Pdf::new("Iki", 1).save(d.path(), "ek.pdf");
    let out_dir = d.path().join("cikti");
    fs::create_dir(&out_dir).unwrap();
    let opts = Options {
        out_dir: Some(out_dir.clone()),
        ..Options::default()
    };
    let pages = [at(0, 1), at(1, 0), at(0, 0)];
    let sources = [a.clone(), b];
    let seen = RefCell::new(vec![]);
    let out = {
        let cancel = AtomicBool::new(false);
        let dir = std::sync::Mutex::new(None);
        let mut ctl = Control::new(&cancel, &|_| {});
        let note = |p: &Path| *dir.lock().unwrap() = Some(p.to_path_buf());
        ctl.dir_created = &note;
        let out = assemble(&sources, &[], &pages, Mode::Each, &opts, &ctl).unwrap();
        seen.borrow_mut().extend(dir.lock().unwrap().take());
        out
    };
    assert_eq!(out.dir, Some(out_dir.join("rapor")));
    assert_eq!(*seen.borrow(), [out_dir.join("rapor")]);
    assert_eq!(
        names(&out_dir.join("rapor")),
        ["rapor-01.pdf", "rapor-02.pdf", "rapor-03.pdf"]
    );
    let got: Vec<Vec<String>> = out
        .files
        .iter()
        .map(|f| texts(&Document::load(f).unwrap()))
        .collect();
    assert_eq!(got, [["Bir 2"], ["Iki 1"], ["Bir 1"]]);
    let sources = [&sources[0], &sources[1]];
    let again = run_with(&sources, &pages, Mode::Each, &opts).unwrap();
    assert_eq!(again.dir, Some(out_dir.join("rapor (1)")));
    // Tek sayfa için klasör açılmaz.
    let one = run_with(&sources, &pages[..1], Mode::Each, &opts).unwrap();
    assert_eq!(
        (one.dir, one.files),
        (None, vec![out_dir.join("rapor.pdf")])
    );
}

/// Etiketli belgelerde on binlerce küçük nesne olur; yerlerini gösteren tablo sıkıştırılmazsa her biri 7
/// bayt tutar.
#[test]
fn thousands_of_small_objects_take_little_room() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Cok", 2);
    let many: Vec<Object> = (0..6_000).map(|i| a.add(i).into()).collect();
    a.page(0).set("Ozel", many);
    let a = a.save(d.path(), "a.pdf");
    for mode in [Mode::Single, Mode::Each] {
        let out = run_with(&[&a], &all(0, 2), mode, &Options::default()).unwrap();
        let file = &out.files[0];
        let size = fs::metadata(file).unwrap().len();
        assert!(size < 60_000, "{mode:?} {size}");
        let doc = Document::load(file).unwrap();
        let page = doc.get_dictionary(page_ids(&doc)[0]).unwrap();
        let last = array(&doc, page, "Ozel").last().unwrap();
        assert_eq!(doc.dereference(last).unwrap().1, &5_999.into());
        assert_eq!(texts(&doc)[0], "Cok 1");
    }
}

#[test]
fn a_cancelled_or_failed_job_leaves_nothing_behind() {
    let d = tempfile::tempdir().unwrap();
    let a = Pdf::new("Bir", 40).save(d.path(), "a.pdf");
    let broken = d.path().join("bozuk.pdf");
    fs::write(&broken, b"%PDF-1.7\nbozuk").unwrap();
    let before = names(d.path());
    for mode in [Mode::Single, Mode::Each] {
        for stop in [0.0, 0.03, 0.5] {
            let cancel = AtomicBool::new(false);
            let progress = |p: f32| {
                if p >= stop {
                    cancel.store(true, Ordering::Relaxed);
                }
            };
            let r = assemble(
                std::slice::from_ref(&a),
                &[],
                &all(0, 40),
                mode,
                &Options::default(),
                &Control::new(&cancel, &progress),
            );
            assert_eq!(r, Err(ConvertError::Cancelled), "{mode:?} {stop}");
            assert_eq!(names(d.path()), before);
        }
        let mut pages = all(0, 40);
        pages.push(at(1, 0));
        let r = run_with(&[&a, &broken], &pages, mode, &Options::default());
        assert_eq!(r, Err(ConvertError::Decode));
        assert_eq!(names(d.path()), before);
    }
}

/// İç içe yapılar çağıranın yığınını tüketmez: Windows'ta ana iş parçacığının yığını 1 MB'tır.
#[test]
fn deeply_nested_documents_do_not_need_the_callers_stack() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Derin", 1);
    let page = a.pages[0];
    let root = a.doc.new_object_id();
    let mut kid = Object::Integer(0);
    for _ in 0..120 {
        let e = dictionary! { "Type" => "StructElem", "S" => "Div", "P" => root, "Pg" => page, "K" => kid };
        kid = a.add(e).into();
    }
    a.doc.objects.insert(
        root,
        dictionary! { "Type" => "StructTreeRoot", "K" => kid }.into(),
    );
    a.root.set("StructTreeRoot", root);
    let mut deep = Object::Integer(1);
    for _ in 0..90 {
        deep = Object::Array(vec![deep]);
    }
    a.page(0).set("Ozel", deep);
    let a = a.save(d.path(), "a.pdf");
    let job = move || {
        assert_eq!(info(&a).unwrap().pages.len(), 1);
        run_with(&[&a], &all(0, 1), Mode::Single, &Options::default()).unwrap()
    };
    let small = std::thread::Builder::new().stack_size(256 * 1024);
    let out = small.spawn(job).unwrap().join().unwrap();
    let doc = Document::load(&out.files[0]).unwrap();
    assert_eq!(tree(&doc).matches("Div").count(), 120);
}

#[test]
fn refuses_what_it_cannot_do() {
    let d = tempfile::tempdir().unwrap();
    let a = Pdf::new("Bir", 2).save(d.path(), "a.pdf");
    let run = |s: &PathBuf, p: &[PageRef]| run_with(&[s], p, Mode::Single, &Options::default());
    assert_eq!(run(&a, &[]), Err(ConvertError::Unsupported));
    assert_eq!(run(&a, &[at(1, 0)]), Err(ConvertError::Unsupported));
    let turned = PageRef {
        source: 0,
        page: 0,
        rotate: 45,
    };
    assert_eq!(run(&a, &[turned]), Err(ConvertError::Unsupported));
    // Dosya, düzenleyici açıkken kısalmış.
    assert_eq!(run(&a, &[at(0, 2)]), Err(ConvertError::Changed));
    let png = d.path().join("resim.pdf");
    fs::write(&png, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    assert_eq!(info(&png), Err(ConvertError::Unsupported));
    // Parolalı belge: şifreleme sözlüğü okunur, parola istenir.
    let mut locked = Pdf::new("Kilit", 1);
    let zeros = || Object::string_literal(vec![7u8; 32]);
    let key = locked.add(dictionary! {
        "Filter" => "Standard", "V" => 1, "R" => 2, "O" => zeros(), "U" => zeros(), "P" => -44,
    });
    locked.doc.trailer.set("Encrypt", key);
    locked.doc.trailer.set(
        "ID",
        vec![Object::string_literal("a"), Object::string_literal("a")],
    );
    let locked = locked.save(d.path(), "kilit.pdf");
    assert_eq!(info(&locked), Err(ConvertError::Encrypted));
    assert_eq!(run(&locked, &[at(0, 0)]), Err(ConvertError::Encrypted));
}

/// Sayfa listesi, dosyanın okunduğu andaki hâline göredir: araya sayfa giren dosyadan silinen sayfa
/// kaydedilir, istenen kaybolurdu.
#[test]
fn a_file_that_changed_after_its_pages_were_read_is_not_saved() {
    let d = tempfile::tempdir().unwrap();
    let a = Pdf::new("Bir", 3).save(d.path(), "a.pdf");
    let b = Pdf::new("Iki", 2).save(d.path(), "b.pdf");
    let sources = [a.clone(), b.clone()];
    let seen = [&a, &b].map(|p| info(p).unwrap().stamp);
    let run = |seen: &[String], pages: &[PageRef], mode| {
        let cancel = AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        assemble(&sources, seen, pages, mode, &Options::default(), &ctl)
    };
    let pages = [at(0, 0), at(0, 2), at(1, 1)];
    // Aynı içerikle yeniden yazılan dosya değişmiş sayılmaz.
    fs::write(&a, fs::read(&a).unwrap()).unwrap();
    assert!(run(&seen, &pages, Mode::Single).is_ok());

    Pdf::new("Yeni", 4).save(d.path(), "b.pdf");
    let before = names(d.path());
    for mode in [Mode::Single, Mode::Each] {
        assert_eq!(run(&seen, &pages, mode), Err(ConvertError::Changed));
        assert_eq!(names(d.path()), before, "{mode:?}");
    }
    // Sayfası alınmayan dosya değişmiş olabilir; kaynaklarla eşleşmeyen liste kabul edilmez.
    assert!(run(&seen, &pages[..2], Mode::Single).is_ok());
    let short = run(&seen[..1], &pages, Mode::Single);
    assert_eq!(short, Err(ConvertError::Unsupported));
}

#[cfg(unix)]
#[test]
fn a_merged_file_is_no_more_readable_than_its_strictest_source() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let a = Pdf::new("Bir", 1).save(d.path(), "a.pdf");
    let b = Pdf::new("Iki", 1).save(d.path(), "b.pdf");
    fs::set_permissions(&a, fs::Permissions::from_mode(0o644)).unwrap();
    fs::set_permissions(&b, fs::Permissions::from_mode(0o600)).unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let (_, _, file) = single(&[&a, &b], &[at(0, 0), at(1, 0)]);
    assert_eq!(mode(&file), 0o600);
    // Sayfası alınmayan dosyanın izni karışmaz: çıktı, yeni açılan bir dosya gibidir.
    let plain = d.path().join("duz.txt");
    fs::write(&plain, "").unwrap();
    let (_, _, file) = single(&[&a, &b], &[at(0, 0)]);
    assert_eq!(mode(&file), 0o644 & mode(&plain));
}

#[test]
fn thumbnails_have_the_page_shape_and_skip_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut a = Pdf::new("Kucuk", 12);
    a.page(3).set("MediaBox", nums(&[0, 0, 800, 200]));
    a.page(5).set("Rotate", 90);
    let a = a.save(d.path(), "a.pdf");
    let i = info(&a).unwrap();
    assert_eq!((i.pages[5].width, i.pages[5].height), (400.0, 300.0));
    for (jpeg, p) in thumbs(&a).iter().zip(&i.pages) {
        let img = image::load_from_memory(jpeg).unwrap();
        assert_eq!(img.width().max(img.height()), 200);
        let (want, got) = (p.width / p.height, img.width() as f32 / img.height() as f32);
        assert!((want / got - 1.0).abs() < 0.03, "{want} {got}");
    }
    // Çizilemeyen sayfa ötekileri durdurmaz, "çizilemedi" diye gelir.
    let cancel = AtomicBool::new(false);
    let mut got = vec![];
    let ctl = Control::new(&cancel, &|_| {});
    thumbnails(&a, &[0, 99, 1], 60, &ctl, &mut |n, j| {
        got.push((n, j.is_some()))
    })
    .unwrap();
    got.sort_unstable();
    assert_eq!(got, [(0, true), (1, true), (99, false)]);

    // Açılınca gigabaytlarca yer tutacak resmin sayfası da çizilmez; resmin verisi eksik bile olsa.
    let mut b = Pdf::new("Dev", 2);
    let mut huge = picture(1);
    if let Object::Stream(s) = &mut huge {
        s.dict.set("Width", 60_000);
        s.dict.set("Height", 60_000);
    }
    let huge = b.add(huge);
    let resources = dictionary! { "XObject" => dictionary! { "Im0" => huge } };
    b.page(1).set("Resources", resources);
    let b = b.save(d.path(), "b.pdf");
    let mut got = vec![];
    thumbnails(&b, &[0, 1], 60, &ctl, &mut |n, j| {
        got.push((n, j.is_some()))
    })
    .unwrap();
    got.sort_unstable();
    assert_eq!(got, [(0, true), (1, false)]);
    let (doc, ..) = single(&[&b], &all(0, 2));
    assert_eq!(pictures(&doc), 1);

    let cancel = AtomicBool::new(true);
    let r = thumbnails(
        &a,
        &[0, 1],
        200,
        &Control::new(&cancel, &|_| {}),
        &mut |_, _| {},
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
}

/// Bulanık test için örnek belgeleri yazar (elle çalıştırılır):
/// `PF_PDF_SEEDS=<klasör> cargo test -p pf-convert --test pdf_pages -- --ignored write_seeds`
#[test]
#[ignore]
fn write_seeds() {
    let dir = PathBuf::from(std::env::var("PF_PDF_SEEDS").expect("PF_PDF_SEEDS"));
    fs::create_dir_all(&dir).unwrap();
    linked(&dir);
    form(&dir, "form", "Ayşe", "Helvetica");
    signed(&dir);
    tagged(&dir, "etiket");
    layered(&dir, "katman", None);
}
