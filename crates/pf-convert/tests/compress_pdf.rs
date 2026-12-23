//! Taranmış PDF küçültme (`pf_convert::compress`, kaynak PDF). Belgeler testin içinde üretilir:
//! sayfa boyu "taranmış" resim (kâğıt dokusu, satır satır yazıya benzeyen koyu izler) ve onun
//! üstünde görünmez metin katmanı (OCR gibi, `3 Tr`), yer imi, bağlantı ve form alanı. Küçültme
//! yalnızca sayfa resimlerine dokunmalı; geri kalan her şey aynen kalmalı.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use image::{DynamicImage, GrayImage, Rgb, RgbImage};
use lopdf::{Document, Object, ObjectId};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use pf_convert::{compress, compress_with, CompressOutput, Control, ConvertError, Method};
use pf_core::{detect, Format};

const BUDGET: Duration = Duration::from_secs(20);

fn run(src: &Path, max: u64, out_dir: Option<&Path>) -> Result<CompressOutput, ConvertError> {
    let cancel = AtomicBool::new(false);
    compress(
        src,
        None,
        max,
        out_dir,
        BUDGET,
        &Control::new(&cancel, &|_| {}),
    )
}

fn run_keep(src: &Path, max: u64, keep: bool) -> Result<CompressOutput, ConvertError> {
    let cancel = AtomicBool::new(false);
    compress_with(
        src,
        None,
        max,
        None,
        BUDGET,
        keep,
        &Control::new(&cancel, &|_| {}),
    )
}

/// Tekrarlanabilir sözde rastgele sayılar.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// Taranmış sayfaya benzeyen resim: hafif sarımsı, gürültülü kâğıt; satır satır "kelimeler"
/// (2–3 piksellik dikey ve yatay izlerden harf benzeri öbekler); `photo` ise sayfanın alt
/// yarısında renkli bir fotoğraf alanı.
fn scan(w: u32, h: u32, seed: u64, photo: bool) -> RgbImage {
    let mut rng = Lcg(seed);
    let mut img = RgbImage::from_fn(w, h, |_, _| {
        let n = (rng.next() % 13) as i32 - 6;
        let c = |b: i32| (b + n).clamp(0, 255) as u8;
        Rgb([c(244), c(241), c(232)])
    });
    let line = (h / 28).max(12);
    let glyph_h = line * 2 / 5;
    let mut y = line;
    let text_end = if photo { h / 2 } else { h - line };
    while y + glyph_h < text_end {
        let mut x = w / 12;
        while x < w - w / 12 {
            let word = 3 + rng.next() % 7;
            for _ in 0..word {
                let gw = glyph_h / 2 + rng.next() % (glyph_h / 3 + 1);
                if x + gw >= w - w / 12 {
                    break;
                }
                let ink = 30 + (rng.next() % 30) as u8;
                // Harf: sol dikey çizgi, bazen üst/alt yatay ve sağ dikey.
                let shape = rng.next();
                for dy in 0..glyph_h {
                    for dx in 0..gw {
                        let left = dx < 3;
                        let right = shape & 1 == 1 && dx + 3 >= gw;
                        let top = shape & 2 == 2 && dy < 3;
                        let mid = shape & 4 == 4 && dy.abs_diff(glyph_h / 2) < 2;
                        if left || right || top || mid {
                            img.put_pixel(x + dx, y + dy, Rgb([ink, ink, ink + 10]));
                        }
                    }
                }
                x += gw + 3;
            }
            x += glyph_h;
        }
        y += line;
    }
    if photo {
        for py in h / 2 + line..h - line {
            for px in w / 10..w - w / 10 {
                let fx = px as f32 / w as f32;
                let fy = py as f32 / h as f32;
                let wave = ((fx * 31.0).sin() * (fy * 23.0).cos() * 50.0) as i32;
                let n = (rng.next() % 40) as i32 - 20;
                let c = |b: f32, k: i32| (b + (wave * k) as f32 + n as f32).clamp(0.0, 255.0) as u8;
                img.put_pixel(
                    px,
                    py,
                    Rgb([
                        c(90.0 + 120.0 * fx, 1),
                        c(140.0 - 60.0 * fy, -1),
                        c(70.0 + 100.0 * fy, 2),
                    ]),
                );
            }
        }
    }
    img
}

fn jpeg(img: &DynamicImage, q: u8) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q);
    // `encode_image` griyi üç bileşenli yazar (PDF'te `DeviceGray` ile uyuşmaz).
    match img {
        DynamicImage::ImageLuma8(g) => enc
            .encode(
                g.as_raw(),
                g.width(),
                g.height(),
                image::ExtendedColorType::L8,
            )
            .unwrap(),
        _ => enc.encode_image(img).unwrap(),
    }
    out
}

fn zlib(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// Bir sayfanın resmi.
#[derive(Clone)]
enum Pic {
    /// Renkli taranmış sayfa (JPEG, kalite 95).
    Color { w: u32, h: u32, seed: u64 },
    /// Gri taranmış sayfa (JPEG, kalite 95).
    Gray { w: u32, h: u32, seed: u64 },
    /// Sıkıştırmasız renkli resim (kayıpsız adım bunu küçültmeli).
    Raw { w: u32, h: u32, seed: u64 },
    /// İki renkli (1 bit) tarama, Flate ile.
    Bilevel { w: u32, h: u32, seed: u64 },
    /// Saydamlık maskeli (SMask) renkli resim.
    Masked { w: u32, h: u32, seed: u64 },
    /// Önceki sayfanın resminin aynısı (aynı nesne).
    SameAsPrevious,
    /// JPEG 2000 (`tests/fixtures/scan.jp2`, 400 × 500); renk uzayı sözlükte yok (JPX'in kendi
    /// uzayı).
    Jpx,
}

struct Spec {
    pages: Vec<Pic>,
    /// Sayfa boyu (punto). Resim sayfayı kaplar.
    page: (f32, f32),
    /// İçerik akışları sıkıştırmasız yazılır (kayıpsız adım sınaması).
    raw_content: bool,
    /// Görünmez metin katmanı.
    text: bool,
    /// İmzalı belge (imza alanı, `/V` dolu).
    signed: bool,
    /// Sahte şifreleme sözlüğü.
    encrypted: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            pages: Vec::new(),
            page: (288.0, 360.0),
            raw_content: false,
            text: true,
            signed: false,
            encrypted: false,
        }
    }
}

fn page_text(i: usize) -> String {
    format!("Pathfinder taranmis sayfa {} OCR metni", i + 1)
}

/// Taranmış belge: her sayfada sayfayı kaplayan resim + görünmez metin + bağlantı; belgede yer
/// imi, form alanı ve bilgi sözlüğü.
fn build(spec: &Spec) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut next = 1;
    let mut alloc = || {
        let r = Ref::new(next);
        next += 1;
        r
    };
    let catalog = alloc();
    let pages_id = alloc();
    let info = alloc();
    let outline = alloc();
    let outline_item = alloc();
    let font = alloc();
    let field = alloc();
    let sig_value = alloc();

    let n = spec.pages.len();
    let page_ids: Vec<Ref> = (0..n).map(|_| alloc()).collect();
    let (pw, ph) = spec.page;

    let mut prev_image: Option<Ref> = None;
    for (i, pic) in spec.pages.iter().enumerate() {
        let content_id = alloc();
        let link = alloc();
        let image_id = match pic {
            Pic::SameAsPrevious => prev_image.expect("önceki resim"),
            _ => alloc(),
        };
        match *pic {
            Pic::Color { w, h, seed } => {
                let data = jpeg(&DynamicImage::ImageRgb8(scan(w, h, seed, true)), 95);
                let mut x = pdf.image_xobject(image_id, &data);
                x.filter(Filter::DctDecode);
                x.width(w as i32);
                x.height(h as i32);
                x.color_space().device_rgb();
                x.bits_per_component(8);
            }
            Pic::Gray { w, h, seed } => {
                let g = DynamicImage::ImageRgb8(scan(w, h, seed, false)).to_luma8();
                let data = jpeg(&DynamicImage::ImageLuma8(g), 95);
                let mut x = pdf.image_xobject(image_id, &data);
                x.filter(Filter::DctDecode);
                x.width(w as i32);
                x.height(h as i32);
                x.color_space().device_gray();
                x.bits_per_component(8);
            }
            Pic::Raw { w, h, seed } => {
                let data = scan(w, h, seed, true).into_raw();
                let mut x = pdf.image_xobject(image_id, &data);
                x.width(w as i32).height(h as i32);
                x.color_space().device_rgb();
                x.bits_per_component(8);
            }
            Pic::Bilevel { w, h, seed } => {
                let g = DynamicImage::ImageRgb8(scan(w, h, seed, false)).to_luma8();
                let data = zlib(&pack_bits(&g));
                let mut x = pdf.image_xobject(image_id, &data);
                x.filter(Filter::FlateDecode);
                x.width(w as i32);
                x.height(h as i32);
                x.color_space().device_gray();
                x.bits_per_component(1);
            }
            Pic::Masked { w, h, seed } => {
                let mask_id = alloc();
                let data = jpeg(&DynamicImage::ImageRgb8(scan(w, h, seed, true)), 95);
                let mut x = pdf.image_xobject(image_id, &data);
                x.filter(Filter::DctDecode);
                x.width(w as i32);
                x.height(h as i32);
                x.color_space().device_rgb();
                x.bits_per_component(8);
                x.s_mask(mask_id);
                x.finish();
                let alpha: Vec<u8> = (0..w * h)
                    .map(|k| if (k % w) < w / 2 { 255 } else { 128 })
                    .collect();
                let packed = zlib(&alpha);
                let mut m = pdf.image_xobject(mask_id, &packed);
                m.filter(Filter::FlateDecode);
                m.width(w as i32);
                m.height(h as i32);
                m.color_space().device_gray();
                m.bits_per_component(8);
            }
            Pic::Jpx => {
                let data =
                    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scan.jp2"))
                        .unwrap();
                let mut x = pdf.image_xobject(image_id, &data);
                x.filter(Filter::JpxDecode);
                x.width(400);
                x.height(500);
            }
            Pic::SameAsPrevious => {}
        }
        prev_image = Some(image_id);

        let mut c = Content::new();
        c.save_state();
        c.transform([pw, 0.0, 0.0, ph, 0.0, 0.0]);
        c.x_object(Name(b"Im0"));
        c.restore_state();
        if spec.text {
            c.begin_text();
            c.set_font(Name(b"F1"), 12.0);
            c.set_text_rendering_mode(pdf_writer::types::TextRenderingMode::Invisible);
            c.next_line(36.0, ph - 48.0);
            c.show(Str(page_text(i).as_bytes()));
            c.end_text();
        }
        let content = c.finish();
        if spec.raw_content {
            pdf.stream(content_id, &content);
        } else {
            let packed = zlib(&content);
            pdf.stream(content_id, &packed).filter(Filter::FlateDecode);
        }

        let mut page = pdf.page(page_ids[i]);
        page.parent(pages_id);
        page.media_box(Rect::new(0.0, 0.0, pw, ph));
        page.contents(content_id);
        let mut annots = vec![link];
        if i == 0 {
            annots.push(field);
        }
        page.annotations(annots);
        let mut res = page.resources();
        res.x_objects().pair(Name(b"Im0"), image_id);
        res.fonts().pair(Name(b"F1"), font);
        res.finish();
        page.finish();

        let mut a = pdf.annotation(link);
        a.subtype(pdf_writer::types::AnnotationType::Link);
        a.rect(Rect::new(10.0, 10.0, 100.0, 30.0));
        a.action()
            .action_type(pdf_writer::types::ActionType::Uri)
            .uri(Str(b"https://example.org/pathfinder"));
    }

    pdf.pages(pages_id)
        .kids(page_ids.iter().copied())
        .count(n as i32);
    pdf.type1_font(font).base_font(Name(b"Helvetica"));
    pdf.document_info(info)
        .title(TextStr("Taranmış belge"))
        .author(TextStr("Pathfinder"));
    pdf.outline(outline)
        .first(outline_item)
        .last(outline_item)
        .count(1);
    let mut item = pdf.outline_item(outline_item);
    item.parent(outline).title(TextStr("Birinci sayfa"));
    item.dest().page(page_ids[0]).fit();
    item.finish();

    // Form alanı (metin kutusu ya da imza).
    {
        let mut f = pdf.indirect(field).dict();
        f.pair(Name(b"Type"), Name(b"Annot"));
        f.pair(Name(b"Subtype"), Name(b"Widget"));
        f.insert(Name(b"Rect"))
            .array()
            .items([150.0f32, 10.0, 260.0, 30.0]);
        f.pair(Name(b"P"), page_ids[0]);
        if spec.signed {
            f.pair(Name(b"FT"), Name(b"Sig"));
            f.pair(Name(b"T"), TextStr("Imza"));
            f.pair(Name(b"V"), sig_value);
        } else {
            f.pair(Name(b"FT"), Name(b"Tx"));
            f.pair(Name(b"T"), TextStr("ad"));
            f.pair(Name(b"V"), TextStr("Ayşe"));
        }
    }
    {
        let mut s = pdf.indirect(sig_value).dict();
        s.pair(Name(b"Type"), Name(b"Sig"));
        s.pair(Name(b"Filter"), Name(b"Adobe.PPKLite"));
        s.pair(Name(b"SubFilter"), Name(b"adbe.pkcs7.detached"));
        s.insert(Name(b"ByteRange")).array().items([0, 10, 20, 30]);
        s.pair(Name(b"Contents"), Str(&[0u8; 16]));
    }

    let mut cat = pdf.catalog(catalog);
    cat.pages(pages_id).outlines(outline);
    {
        let mut form = cat.insert(Name(b"AcroForm")).dict();
        form.insert(Name(b"Fields")).array().item(field);
        if spec.signed {
            form.pair(Name(b"SigFlags"), 3);
        }
    }
    cat.finish();

    let mut bytes = pdf.finish();
    if spec.encrypted {
        bytes = add_fake_encryption(&bytes);
    }
    bytes
}

/// 8 bitlik griyi 1 bite indirir (eşik 128; 1 = beyaz).
fn pack_bits(g: &GrayImage) -> Vec<u8> {
    let (w, h) = g.dimensions();
    let row = w.div_ceil(8) as usize;
    let mut out = vec![0u8; row * h as usize];
    for (x, y, p) in g.enumerate_pixels() {
        if p[0] >= 128 {
            out[y as usize * row + (x / 8) as usize] |= 0x80 >> (x % 8);
        }
    }
    out
}

/// Sonuna şifreleme sözlüğü olan bir güncelleme ekler (RC4 40 bit, parolası bilinmeyen sahte
/// değerlerle). Okuyucular belgeyi şifreli sayar.
fn add_fake_encryption(src: &[u8]) -> Vec<u8> {
    let mut doc = Document::load_mem(src).unwrap();
    let mut d = lopdf::Dictionary::new();
    d.set("Filter", Object::Name(b"Standard".to_vec()));
    d.set("V", 1);
    d.set("R", 2);
    d.set("O", Object::string_literal(vec![7u8; 32]));
    d.set("U", Object::string_literal(vec![9u8; 32]));
    d.set("P", -44);
    let enc = doc.add_object(d);
    doc.trailer.set("Encrypt", enc);
    doc.trailer.set(
        "ID",
        vec![
            Object::string_literal(vec![1u8; 16]),
            Object::string_literal(vec![1u8; 16]),
        ],
    );
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn put(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    p
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Belgedeki resim nesneleri: (genişlik, yükseklik, süzgeç, bit derinliği).
fn images(doc: &Document) -> BTreeMap<ObjectId, (i64, i64, String, i64)> {
    let mut out = BTreeMap::new();
    for (&id, o) in &doc.objects {
        let Ok(s) = o.as_stream() else { continue };
        if s.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Image") {
            continue;
        }
        let num = |k: &[u8]| s.dict.get(k).and_then(Object::as_i64).unwrap_or(0);
        let filter = s
            .filters()
            .map(|f| {
                f.iter()
                    .map(|n| String::from_utf8_lossy(n).into_owned())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        out.insert(
            id,
            (
                num(b"Width"),
                num(b"Height"),
                filter,
                num(b"BitsPerComponent"),
            ),
        );
    }
    out
}

/// Sayfa sayfa çözülmüş içerik akışları: metin katmanı ve çizim komutları.
fn contents(doc: &Document) -> Vec<Vec<u8>> {
    doc.page_iter().map(|p| doc.get_page_content(p)).collect()
}

/// Her sayfanın resim adı → nesne eşlemesi (hangi resmin hangi sayfada olduğu).
fn page_images(doc: &Document) -> Vec<Vec<ObjectId>> {
    doc.page_iter()
        .map(|p| {
            let (res, _) = doc.get_page_resources(p).unwrap();
            let x = res
                .unwrap()
                .get(b"XObject")
                .and_then(Object::as_dict)
                .unwrap();
            x.iter().map(|(_, v)| v.as_reference().unwrap()).collect()
        })
        .collect()
}

/// Kaynak ile sonuç arasında resimler dışında hiçbir şeyin değişmediğini sınar: sayfa sayısı,
/// içerik akışları (metin katmanı), metin, yer imleri, bağlantılar, form alanları, sayfa boyları.
/// Bilgi sözlüğü varsayılanda (metadata koruma kapalı) atılır.
fn assert_same_document(before: &Document, after: &Document) {
    assert_same_document_keeping(before, after, false);
}

fn assert_same_document_keeping(before: &Document, after: &Document, keep: bool) {
    assert_eq!(before.get_pages().len(), after.get_pages().len());
    assert_eq!(contents(before), contents(after), "içerik akışları değişti");
    let pages: Vec<u32> = (1..=before.get_pages().len() as u32).collect();
    assert_eq!(
        before.extract_text(&pages).unwrap(),
        after.extract_text(&pages).unwrap(),
        "metin katmanı değişti"
    );
    let info = |d: &Document| {
        let id = d.trailer.get(b"Info").ok()?.as_reference().ok()?;
        d.get_dictionary(id).ok().cloned()
    };
    if keep {
        assert_eq!(info(before), info(after), "bilgi sözlüğü değişti");
    } else {
        assert!(info(before).is_some());
        assert_eq!(info(after), None, "bilgi sözlüğü atılmadı");
    }
    let outlines = |d: &Document| {
        let o = d.catalog().unwrap().get(b"Outlines").unwrap();
        let o = d.get_dictionary(o.as_reference().unwrap()).unwrap();
        let first = o.get(b"First").unwrap().as_reference().unwrap();
        let item = d.get_dictionary(first).unwrap();
        item.get(b"Title").unwrap().as_str().unwrap().to_vec()
    };
    assert_eq!(outlines(before), outlines(after), "yer imi değişti");
    let annots = |d: &Document| -> Vec<Vec<u8>> {
        d.page_iter()
            .flat_map(|p| d.get_page_annotations(p).unwrap())
            .map(|a| {
                let mut a = a.clone();
                // `/P` sayfaya başvurur; nesne numarası değişebilir, içerik aynı kalmalı.
                a.remove(b"P");
                format!("{a:?}").into_bytes()
            })
            .collect()
    };
    assert_eq!(
        annots(before),
        annots(after),
        "bağlantı ya da form alanı değişti"
    );
    let form = |d: &Document| {
        let f = d.catalog().unwrap().get(b"AcroForm").unwrap();
        let f = match f {
            Object::Reference(id) => d.get_dictionary(*id).unwrap(),
            o => o.as_dict().unwrap(),
        };
        f.get(b"Fields").unwrap().as_array().unwrap().len()
    };
    assert_eq!(form(before), form(after));
    let boxes = |d: &Document| -> Vec<String> {
        d.page_iter()
            .map(|p| {
                format!(
                    "{:?}",
                    d.get_dictionary(p).unwrap().get(b"MediaBox").unwrap()
                )
            })
            .collect()
    };
    assert_eq!(boxes(before), boxes(after));
}

/// Belgenin bütün nesnelerinin metni: sözlükler ve (açılmış) akış içerikleri. Nesne akışlarındaki
/// nesneler `lopdf` tarafından zaten ayrı nesne olarak okunur.
fn all_objects_text(doc: &Document) -> Vec<u8> {
    let mut out = format!("{:?}", doc.trailer).into_bytes();
    for o in doc.objects.values() {
        match o {
            Object::Stream(s) => {
                out.extend(format!("{:?}", s.dict).bytes());
                out.extend(
                    s.decompressed_content()
                        .unwrap_or_else(|_| s.content.clone()),
                );
            }
            o => out.extend(format!("{o:?}").bytes()),
        }
    }
    out
}

fn has(hay: &[u8], m: &str) -> bool {
    hay.windows(m.len()).any(|w| w == m.as_bytes())
}

/// Taranmış belgenin kişisel izleri: bilgi sözlüğü (yazar, üretici, tarihler, özel anahtar), XMP,
/// sayfanın uygulama verisi (`PieceInfo`) ve gömülü JPEG'in EXIF'i. Varsayılanda hiçbiri çıktıya
/// geçmez; sayfa sayısı, metin, resim pikselleri (kayıpsız yolda) aynı kalır. Koruma açıkken kalır.
#[test]
fn pdf_metadata_is_removed_unless_asked() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&Spec {
        pages: vec![
            Pic::Color {
                w: 400,
                h: 500,
                seed: 31,
            },
            Pic::Raw {
                w: 400,
                h: 500,
                seed: 32,
            },
        ],
        raw_content: true,
        ..Default::default()
    });
    let mut doc = Document::load_mem(&bytes).unwrap();
    let info_id = doc.trailer.get(b"Info").unwrap().as_reference().unwrap();
    let info = doc.get_dictionary_mut(info_id).unwrap();
    info.set("Author", Object::string_literal("GIZLI-YAZAR"));
    info.set("Producer", Object::string_literal("GIZLI-URETICI"));
    info.set("Creator", Object::string_literal("GIZLI-OLUSTURAN"));
    info.set("CreationDate", Object::string_literal("D:19990909090909Z"));
    info.set("GizliIz", Object::string_literal("GIZLI-OZEL"));
    let xmp = lopdf::Stream::new(
        lopdf::dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        b"<x:xmpmeta><dc:creator>GIZLI-XMP</dc:creator></x:xmpmeta>".to_vec(),
    );
    let xmp_id = doc.add_object(xmp);
    doc.catalog_mut().unwrap().set("Metadata", xmp_id);
    let first_page = *doc.get_pages().get(&1).unwrap();
    doc.get_dictionary_mut(first_page)
        .unwrap()
        .set("PieceInfo", {
            let mut app = lopdf::Dictionary::new();
            app.set("LastModified", Object::string_literal("D:19990909"));
            app.set("Private", Object::string_literal("GIZLI-PIECE"));
            let mut piece = lopdf::Dictionary::new();
            piece.set("Uygulama", app);
            piece
        });
    // Gömülü JPEG'e (DCT) EXIF bölümü.
    let jpeg_id = page_images(&doc)[0][0];
    let jpeg_pixels = |doc: &Document| {
        let s = doc.get_object(jpeg_id).unwrap().as_stream().unwrap();
        image::load_from_memory(&s.content)
            .unwrap()
            .to_rgb8()
            .into_raw()
    };
    {
        let s = doc
            .get_object_mut(jpeg_id)
            .unwrap()
            .as_stream_mut()
            .unwrap();
        let mut c = s.content[..2].to_vec();
        let body = b"Exif\0\0GIZLI-EXIF";
        c.extend([0xFF, 0xE1]);
        c.extend(((body.len() + 2) as u16).to_be_bytes());
        c.extend(body);
        c.extend(&s.content[2..]);
        s.set_content(c);
    }
    let mut src_bytes = Vec::new();
    doc.save_to(&mut src_bytes).unwrap();
    let src = put(d.path(), "kisisel.pdf", &src_bytes);
    let before = Document::load_mem(&src_bytes).unwrap();
    let marks = [
        "GIZLI-YAZAR",
        "GIZLI-URETICI",
        "GIZLI-OLUSTURAN",
        "19990909",
        "GIZLI-OZEL",
        "GIZLI-XMP",
        "GIZLI-PIECE",
        "GIZLI-EXIF",
    ];
    let all = all_objects_text(&before);
    for m in marks {
        assert!(has(&all, m), "kaynakta {m} yok");
    }

    // Kayıpsız yol (sıkıştırmasız içerik ve ham resim yeniden paketlenir).
    let o = run_keep(&src, src_bytes.len() as u64 - 1, false).unwrap();
    assert_eq!(o.method, Method::Lossless);
    let out = fs::read(&o.file).unwrap();
    let after = Document::load_mem(&out).unwrap();
    let all = all_objects_text(&after);
    for m in marks {
        assert!(!has(&all, m), "varsayılanda {m} kaldı");
        assert!(!has(&out, m), "varsayılanda {m} dosyada");
    }
    assert_same_document(&before, &after);
    assert!(after.catalog().unwrap().get(b"Metadata").is_err());
    assert_eq!(
        jpeg_pixels(&before),
        jpeg_pixels(&after),
        "JPEG pikselleri değişti"
    );
    fs::remove_file(&o.file).unwrap();

    // Kayıplı yol.
    let o = run_keep(&src, src_bytes.len() as u64 / 3, false).unwrap();
    assert_ne!(o.method, Method::Lossless);
    let out = fs::read(&o.file).unwrap();
    let after = Document::load_mem(&out).unwrap();
    let all = all_objects_text(&after);
    for m in marks {
        assert!(!has(&all, m), "kayıplı: varsayılanda {m} kaldı");
    }
    assert_eq!(after.get_pages().len(), 2);
    fs::remove_file(&o.file).unwrap();

    // Koruma açıkken bilgi sözlüğü, XMP ve EXIF kalır.
    let o = run_keep(&src, src_bytes.len() as u64 - 1, true).unwrap();
    let after = Document::load_mem(&fs::read(&o.file).unwrap()).unwrap();
    assert_same_document_keeping(&before, &after, true);
    let all = all_objects_text(&after);
    for m in marks {
        assert!(has(&all, m), "koruma açıkken {m} yok");
    }
    assert_eq!(fs::read(&src).unwrap(), src_bytes, "kaynak değişti");
}

/// Sonucun her sayfasını kaynakla karşılaştırır (pf_convert ile PNG'ye çizip): sayfalar
/// görünüşte aynı kalmalı. Dönen değer en kötü sayfanın PSNR'si (dB).
fn worst_page_psnr(src: &Path, out: &Path) -> f64 {
    let render = |p: &Path| -> Vec<image::RgbImage> {
        let d = tempfile::tempdir().unwrap();
        let copy = d.path().join("x.pdf");
        fs::copy(p, &copy).unwrap();
        let cancel = AtomicBool::new(false);
        let o = pf_convert::convert(
            &copy,
            Format::Png,
            &pf_convert::Options {
                pdf_scale: 1.0,
                ..Default::default()
            },
            &Control::new(&cancel, &|_| {}),
        )
        .unwrap();
        o.files
            .iter()
            .map(|f| image::open(f).unwrap().to_rgb8())
            .collect()
    };
    let a = render(src);
    let b = render(out);
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(&b)
        .map(|(x, y)| {
            assert_eq!(x.dimensions(), y.dimensions());
            let mse: f64 = x
                .as_raw()
                .iter()
                .zip(y.as_raw())
                .map(|(&p, &q)| (f64::from(p) - f64::from(q)).powi(2))
                .sum::<f64>()
                / x.as_raw().len() as f64;
            10.0 * (255.0f64.powi(2) / mse.max(1e-9)).log10()
        })
        .fold(f64::INFINITY, f64::min)
}

fn scan_spec() -> Spec {
    Spec {
        pages: vec![
            Pic::Color {
                w: 1200,
                h: 1500,
                seed: 1,
            },
            Pic::Gray {
                w: 1200,
                h: 1500,
                seed: 2,
            },
            Pic::Color {
                w: 1200,
                h: 1500,
                seed: 3,
            },
        ],
        ..Default::default()
    }
}

#[test]
fn scanned_pdf_fits_and_keeps_text_links_bookmarks_and_forms() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "tarama.pdf", &bytes);
    let max = bytes.len() as u64 / 2;
    let o = run(&src, max, None).unwrap();
    assert_eq!(o.method, Method::Lossy);
    assert_eq!(o.before, bytes.len() as u64);
    let out = fs::read(&o.file).unwrap();
    assert_eq!(out.len() as u64, o.after);
    assert!(o.after <= max, "{} > {max}", o.after);
    assert_eq!(o.file, d.path().join("tarama (1).pdf"));
    assert_eq!(detect(&o.file).unwrap().format, Format::Pdf);
    assert_eq!(fs::read(&src).unwrap(), bytes, "kaynak değişti");
    assert_eq!(files_in(d.path()), ["tarama (1).pdf", "tarama.pdf"]);

    let before = Document::load_mem(&bytes).unwrap();
    let after = Document::load_mem(&out).unwrap();
    assert_same_document(&before, &after);
    // Bu sınırda çözünürlük korunur; resimler JPEG olarak yeniden sıkıştırılır.
    for (_, (w, h, filter, bpc)) in images(&after) {
        assert_eq!((w, h), (1200, 1500));
        assert_eq!(filter, "DCTDecode");
        assert_eq!(bpc, 8);
    }
    // Sayfalar gözle aynı kalır (72 dpi'de çizilip karşılaştırılır).
    let psnr = worst_page_psnr(&src, &o.file);
    assert!(psnr > 30.0, "{psnr:.1} dB");
}

#[test]
fn tight_limit_lowers_resolution_but_not_below_120_dpi() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "tarama.pdf", &bytes);
    // Sayfa 4 × 5 inç, resim 1200 × 1500: 300 dpi. 120 dpi'nin altına inilmez: 480 × 600.
    let max = bytes.len() as u64 / 20;
    let o = run(&src, max, None).unwrap();
    assert_eq!(o.method, Method::Resized);
    assert!(o.after <= max);
    let after = Document::load_mem(&fs::read(&o.file).unwrap()).unwrap();
    assert_same_document(&Document::load_mem(&bytes).unwrap(), &after);
    for (_, (w, h, _, _)) in images(&after) {
        assert!(w < 1200, "{w}");
        assert!(w >= 480 && h >= 600, "{w} × {h}");
        // En-boy oranı korunur.
        assert!((w as f64 / h as f64 - 0.8).abs() < 0.01, "{w} × {h}");
    }
}

#[test]
fn limit_below_120_dpi_cannot_be_reached_and_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "tarama.pdf", &bytes);
    assert_eq!(run(&src, 12_000, None), Err(ConvertError::CannotReach));
    assert_eq!(files_in(d.path()), ["tarama.pdf"]);
}

#[test]
fn lossless_when_repacking_is_enough() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&Spec {
        pages: vec![Pic::Raw {
            w: 500,
            h: 625,
            seed: 4,
        }],
        raw_content: true,
        ..Default::default()
    });
    let src = put(d.path(), "ham.pdf", &bytes);
    let o = run(&src, bytes.len() as u64 - 1, None).unwrap();
    assert_eq!(o.method, Method::Lossless);
    let before = Document::load_mem(&bytes).unwrap();
    let after = Document::load_mem(&fs::read(&o.file).unwrap()).unwrap();
    assert_same_document(&before, &after);
    // Pikseller bit bit aynı.
    let pixels = |doc: &Document| {
        let id = page_images(doc)[0][0];
        doc.get_object(id)
            .unwrap()
            .as_stream()
            .unwrap()
            .decompressed_content()
            .unwrap()
    };
    assert_eq!(pixels(&before), pixels(&after));
    assert!(o.after < bytes.len() as u64 / 2, "{}", o.after);
}

#[test]
fn bilevel_and_masked_images_stay_untouched() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&Spec {
        pages: vec![
            Pic::Bilevel {
                w: 1200,
                h: 1500,
                seed: 5,
            },
            Pic::Masked {
                w: 1000,
                h: 1250,
                seed: 6,
            },
            Pic::Color {
                w: 1200,
                h: 1500,
                seed: 8,
            },
        ],
        ..Default::default()
    });
    let src = put(d.path(), "karisik.pdf", &bytes);
    // Yalnızca üçüncü sayfanın resmi küçültülebilir.
    let max = bytes.len() as u64 * 3 / 4;
    let o = run(&src, max, None).unwrap();
    assert!(o.after <= max);
    let before = Document::load_mem(&bytes).unwrap();
    let after = Document::load_mem(&fs::read(&o.file).unwrap()).unwrap();
    assert_same_document(&before, &after);
    let stream = |doc: &Document, page: usize| {
        let id = page_images(doc)[page][0];
        doc.get_object(id).unwrap().as_stream().unwrap().clone()
    };
    // İki renkli resim: pikseller aynı.
    assert_eq!(
        stream(&before, 0).decompressed_content().unwrap(),
        stream(&after, 0).decompressed_content().unwrap()
    );
    // Maskeli resim (maskenin dışındaki görünmeyen pikseller kenarlara karışmasın diye) ve maskesi
    // bayt bayt aynı.
    assert_eq!(stream(&before, 1).content, stream(&after, 1).content);
    let mask = |doc: &Document| {
        let m = stream(doc, 1)
            .dict
            .get(b"SMask")
            .unwrap()
            .as_reference()
            .unwrap();
        doc.get_object(m)
            .unwrap()
            .as_stream()
            .unwrap()
            .decompressed_content()
            .unwrap()
    };
    assert_eq!(mask(&before), mask(&after));
    assert_eq!(images(&after)[&page_images(&after)[2][0]].2, "DCTDecode");
    assert!(stream(&after, 2).content.len() < stream(&before, 2).content.len());
}

#[test]
fn jpeg2000_page_images_become_jpeg_in_their_own_colour_space() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&Spec {
        pages: vec![Pic::Jpx],
        // 400 × 500 resim 4 × 5 inçlik sayfada 100 dpi: çözünürlük düşürülmez.
        ..Default::default()
    });
    let src = put(d.path(), "jpx.pdf", &bytes);
    let max = bytes.len() as u64 * 7 / 10;
    let o = run(&src, max, None).unwrap();
    assert_eq!(o.method, Method::Lossy);
    let after = Document::load_mem(&fs::read(&o.file).unwrap()).unwrap();
    assert_same_document(&Document::load_mem(&bytes).unwrap(), &after);
    let id = page_images(&after)[0][0];
    let dict = &after.get_object(id).unwrap().as_stream().unwrap().dict;
    assert_eq!(
        dict.get(b"Filter").unwrap().as_name().unwrap(),
        b"DCTDecode"
    );
    assert_eq!(
        dict.get(b"ColorSpace").unwrap().as_name().unwrap(),
        b"DeviceRGB"
    );
    let psnr = worst_page_psnr(&src, &o.file);
    assert!(psnr > 30.0, "{psnr:.1} dB");
}

#[test]
fn shared_image_is_compressed_once() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&Spec {
        pages: vec![
            Pic::Color {
                w: 1000,
                h: 1250,
                seed: 7,
            },
            Pic::SameAsPrevious,
        ],
        ..Default::default()
    });
    let src = put(d.path(), "ortak.pdf", &bytes);
    let max = bytes.len() as u64 / 3;
    let o = run(&src, max, None).unwrap();
    let after = Document::load_mem(&fs::read(&o.file).unwrap()).unwrap();
    let p = page_images(&after);
    assert_eq!(p[0], p[1], "iki sayfa aynı resmi göstermeli");
    assert_eq!(images(&after).len(), 1);
}

#[test]
fn already_small_and_other_formats() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "tarama.pdf", &bytes);
    assert_eq!(
        run(&src, bytes.len() as u64, None),
        Err(ConvertError::AlreadySmall)
    );
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    // PDF yalnızca PDF olarak küçültülür; başka biçime dönüştürmek `convert`'in işi.
    assert_eq!(
        compress(&src, Some(Format::Jpeg), 1000, None, BUDGET, &ctl),
        Err(ConvertError::Unsupported)
    );
    assert_eq!(
        compress(
            &src,
            Some(Format::Pdf),
            bytes.len() as u64,
            None,
            BUDGET,
            &ctl
        ),
        Err(ConvertError::AlreadySmall)
    );
    assert_eq!(files_in(d.path()), ["tarama.pdf"]);
}

#[test]
fn pdf_without_images_cannot_reach() {
    let d = tempfile::tempdir().unwrap();
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2)).kids([Ref::new(3)]).count(1);
    pdf.page(Ref::new(3))
        .parent(Ref::new(2))
        .media_box(Rect::new(0.0, 0.0, 200.0, 200.0));
    let bytes = pdf.finish();
    let src = put(d.path(), "bos.pdf", &bytes);
    assert_eq!(run(&src, 100, None), Err(ConvertError::CannotReach));
    assert_eq!(files_in(d.path()), ["bos.pdf"]);
}

#[test]
fn encrypted_and_signed_pdfs_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let mut spec = scan_spec();
    spec.encrypted = true;
    let enc = build(&spec);
    let src = put(d.path(), "sifreli.pdf", &enc);
    assert_eq!(run(&src, 1000, None), Err(ConvertError::Encrypted));

    let mut spec = scan_spec();
    spec.signed = true;
    let signed = build(&spec);
    let src = put(d.path(), "imzali.pdf", &signed);
    // Yeniden yazmak imzayı geçersiz kılar: küçültülmez.
    assert_eq!(
        run(&src, signed.len() as u64 / 3, None),
        Err(ConvertError::Signed)
    );
    assert_eq!(ConvertError::Signed.code(), "signed");
    assert_eq!(files_in(d.path()), ["imzali.pdf", "sifreli.pdf"]);
}

#[test]
fn damaged_pdf_is_an_error_not_a_panic() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "kesik.pdf", &bytes[..400]);
    let r = run(&src, 100, None);
    assert!(
        matches!(
            r,
            Err(ConvertError::Decode) | Err(ConvertError::CannotReach)
        ),
        "{r:?}"
    );
    let src = put(
        d.path(),
        "cop.pdf",
        b"%PDF-1.7\n\x00\x01\x02 garbage garbage",
    );
    assert_eq!(run(&src, 10, None), Err(ConvertError::Decode));
    assert_eq!(files_in(d.path()), ["cop.pdf", "kesik.pdf"]);
}

#[test]
fn cancel_and_progress() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "tarama.pdf", &bytes);
    let max = bytes.len() as u64 / 3;

    let cancel = AtomicBool::new(false);
    let progress = |p: f32| {
        if p > 0.15 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let r = compress(
        &src,
        None,
        max,
        None,
        BUDGET,
        &Control::new(&cancel, &progress),
    );
    assert_eq!(r, Err(ConvertError::Cancelled));
    assert_eq!(files_in(d.path()), ["tarama.pdf"]);

    let seen = std::sync::Mutex::new(Vec::new());
    let cancel = AtomicBool::new(false);
    let progress = |p: f32| seen.lock().unwrap().push(p);
    let out = tempfile::tempdir().unwrap();
    let o = compress(
        &src,
        None,
        max,
        Some(out.path()),
        BUDGET,
        &Control::new(&cancel, &progress),
    )
    .unwrap();
    assert_eq!(o.file, out.path().join("tarama.pdf"));
    let seen = seen.into_inner().unwrap();
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(seen.last(), Some(&1.0));
    assert!(seen.len() >= 5, "{seen:?}");
}

#[test]
fn zero_budget_still_fits() {
    let d = tempfile::tempdir().unwrap();
    let bytes = build(&scan_spec());
    let src = put(d.path(), "tarama.pdf", &bytes);
    let max = bytes.len() as u64 / 5;
    let cancel = AtomicBool::new(false);
    let o = compress(
        &src,
        None,
        max,
        None,
        Duration::ZERO,
        &Control::new(&cancel, &|_| {}),
    )
    .unwrap();
    assert!(o.after <= max);
}

/// Bulanık test ve ölçüm için örnek belgeleri yazar (elle çalıştırılır):
/// `PF_PDF_SEEDS=<klasör> cargo test -p pf-convert --test compress_pdf -- --ignored write_seeds`
#[test]
#[ignore]
fn write_seeds() {
    let dir = PathBuf::from(std::env::var("PF_PDF_SEEDS").expect("PF_PDF_SEEDS"));
    fs::create_dir_all(&dir).unwrap();
    let small = |seed| Pic::Color {
        w: 400,
        h: 500,
        seed,
    };
    let specs = [
        (
            "yapi-renkli.pdf",
            Spec {
                pages: vec![
                    small(1),
                    Pic::Gray {
                        w: 400,
                        h: 500,
                        seed: 2,
                    },
                    Pic::SameAsPrevious,
                ],
                ..Default::default()
            },
        ),
        (
            "yapi-karisik.pdf",
            Spec {
                pages: vec![
                    Pic::Bilevel {
                        w: 600,
                        h: 750,
                        seed: 3,
                    },
                    Pic::Masked {
                        w: 400,
                        h: 500,
                        seed: 4,
                    },
                    Pic::Raw {
                        w: 300,
                        h: 375,
                        seed: 5,
                    },
                ],
                raw_content: true,
                ..Default::default()
            },
        ),
        (
            "yapi-jpx.pdf",
            Spec {
                pages: vec![Pic::Jpx, small(7)],
                ..Default::default()
            },
        ),
        (
            "yapi-imzali.pdf",
            Spec {
                pages: vec![small(6)],
                signed: true,
                ..Default::default()
            },
        ),
    ];
    for (name, spec) in specs {
        fs::write(dir.join(name), build(&spec)).unwrap();
    }
}
