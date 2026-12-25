//! Sayfaların küçük resimleri.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::object::{Array, Dict, Name, ObjRef, Object, Stream};
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, RgbaImage};

use super::source;
use crate::{Control, ConvertError};

/// Aynı anda çizilen sayfa. Az tutulur: küçük resimler süren dönüşümleri yavaşlatmasın.
const THREADS: usize = 4;
/// Küçük resmin uzun kenarının sınırları (piksel).
const SIDE: std::ops::RangeInclusive<u32> = 32..=2048;
/// Aynı anda açılan sayfa resimlerine ayrılan bellek (yaklaşık). Tek başına bunu aşan sayfa yalnız
/// çizilir: A0 boyunda taranmış dört plan birlikte açılınca 8 GB tutuyordu.
const BUDGET: u64 = 768 << 20;
/// Açılınca bundan çok yer tutacak resmi olan sayfa çizilmez: birkaç megabaytlık dosya bütün belleği
/// doldurabilirdi.
const MAX_PICTURE: u64 = 3 << 30;
/// Çizim komutları bundan çok yer tutacak sayfa çizilmez: 1 MB'lık dosyada 40 milyon kutu olabilir.
const MAX_WORK: u64 = 3 << 29;
/// Bu kadarı sıraya girmez.
const LIGHT: u64 = 32 << 20;
/// Bir sayfanın (formlarıyla birlikte) açılacak en uzun çizim komutları.
const MAX_CONTENT: usize = 64 << 20;
/// Bir akışta uygulanan en çok süzgeç.
const MAX_FILTERS: usize = 8;
/// İç içe form nesnelerinde bakılacak en büyük derinlik: resimler ve komutlar için.
const MAX_DEPTH: usize = 8;
const MAX_NESTED: usize = 64;
/// Bu süre boyunca hiçbir sayfa bitmezse kalanlar önizlemesiz bırakılır. Kendini çağıran bir form
/// nesnesi (bozuk dosyada görüldü) çizimi sonsuza uzatıyor, belleği saniyede 50 MB büyütüyordu.
const PATIENCE: Duration = Duration::from_secs(20);

/// `pages`'teki sayfaları ([`super::PageInfo::thumb`]) uzun kenarı `side` piksel olacak biçimde çizer;
/// hazır olan hemen `ready`'ye verilir (JPEG). Çizilemeyen sayfa `None` gelir.
pub fn thumbnails(
    src: &Path,
    pages: &[u32],
    side: u32,
    ctl: &Control<'_>,
    ready: &mut dyn FnMut(u32, Option<Vec<u8>>),
) -> Result<(), ConvertError> {
    let data = source::read(src)?;
    let open = || {
        Pdf::new(data).map_err(|e| match e {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => ConvertError::Encrypted,
            _ => ConvertError::Decode,
        })
    };
    let work = Work {
        pdf: caught(open)?,
        pages: pages.to_vec(),
        side: side.clamp(*SIDE.start(), *SIDE.end()) as f32,
        next: AtomicUsize::new(0),
        stop: AtomicBool::new(false),
        gate: Gate::default(),
        most: MAX_WORK,
    };
    work.run(PATIENCE, ctl, ready)
}

/// Çizim işi. İş parçacıklarıyla ortak sahiplenilir: takılan biri beklenmeden bırakılabilir (işçi süreç
/// iş bitince kapanır, onu da götürür).
struct Work {
    pdf: Pdf,
    pages: Vec<u32>,
    side: f32,
    /// Sıradaki sayfa.
    next: AtomicUsize,
    stop: AtomicBool,
    gate: Gate,
    /// Komutları bundan çok yer tutacak sayfa çizilmez.
    most: u64,
}

impl Work {
    fn run(
        self,
        patience: Duration,
        ctl: &Control<'_>,
        ready: &mut dyn FnMut(u32, Option<Vec<u8>>),
    ) -> Result<(), ConvertError> {
        let threads = std::thread::available_parallelism()
            .map_or(2, |n| n.get().div_ceil(2))
            .clamp(1, THREADS)
            .min(self.pages.len());
        let work = Arc::new(self);
        let (tx, rx) = mpsc::channel();
        for _ in 0..threads {
            let (tx, work) = (tx.clone(), Arc::clone(&work));
            let _ = std::thread::Builder::new().spawn(move || work.draw_pages(&tx));
        }
        drop(tx);
        let mut left: HashSet<u32> = work.pages.iter().copied().collect();
        let mut last = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok((n, jpeg)) => {
                    last = Instant::now();
                    left.remove(&n);
                    ready(n, jpeg);
                }
                Err(RecvTimeoutError::Timeout)
                    if ctl.check().is_ok() && last.elapsed() < patience => {}
                Err(_) => break,
            }
        }
        work.stop.store(true, Ordering::Relaxed);
        ctl.check()?;
        for n in work.pages.iter().filter(|n| left.contains(n)) {
            ready(*n, None);
        }
        Ok(())
    }

    fn draw_pages(&self, tx: &mpsc::Sender<(u32, Option<Vec<u8>>)>) {
        let cache = RenderCache::new();
        let (mut known, mut forms) = (HashMap::new(), HashMap::new());
        while let Some(&n) = self.pages.get(self.next.fetch_add(1, Ordering::Relaxed)) {
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
            // Tek bir sayfanın çizilememesi ötekileri durdurmaz.
            let cost = caught(|| Ok(page_weight(&self.pdf, n, &mut known))).unwrap_or(0);
            let work = caught(|| Ok(page_work(&self.pdf, n, &mut forms))).unwrap_or(0);
            let page = || caught(|| draw(&self.pdf, &cache, n, self.side)).ok();
            let full = cost.saturating_add(if work > LIGHT { work } else { 0 });
            let jpeg = (cost <= MAX_PICTURE && work <= self.most)
                .then(|| self.gate.pass(full, page))
                .flatten();
            if tx.send((n, jpeg)).is_err() {
                break;
            }
        }
    }
}

/// Okuyucunun bozuk dosyada panik etmesi "bozuk dosya" hatasıdır.
fn caught<T>(work: impl FnOnce() -> Result<T, ConvertError>) -> Result<T, ConvertError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or(Err(ConvertError::Decode))
}

/// Büyük resimli sayfaları sıraya koyar: açık olanların toplamı `BUDGET`'ı aşmaz.
#[derive(Default)]
struct Gate {
    used: Mutex<u64>,
    freed: Condvar,
}

impl Gate {
    /// `work` panik etmemelidir (yeri geri verilmezdi).
    fn pass<T>(&self, cost: u64, work: impl FnOnce() -> T) -> T {
        // Resimsiz sayfa beklemez.
        if cost == 0 {
            return work();
        }
        let ok = PoisonError::into_inner;
        let mut used = self.used.lock().unwrap_or_else(ok);
        while *used > 0 && *used + cost > BUDGET {
            used = self.freed.wait(used).unwrap_or_else(ok);
        }
        *used += cost;
        drop(used);
        let out = work();
        *self.used.lock().unwrap_or_else(ok) -= cost;
        self.freed.notify_all();
        out
    }
}

/// Sayfanın çizim komutları (çağırdığı formlarla) çizilirken bellekte yaklaşık kaç bayt tutar.
fn page_work(pdf: &Pdf, page: u32, forms: &mut HashMap<ObjRef, u64>) -> u64 {
    let Some(p) = pdf.pages().get(page as usize) else {
        return 0;
    };
    let raw = p.raw();
    let mut streams = vec![];
    if let Some(s) = raw.get::<Stream<'_>>("Contents") {
        streams.push(s);
    } else if let Some(all) = raw.get::<Array<'_>>("Contents") {
        streams.extend(all.iter::<Object<'_>>().filter_map(Object::into_stream));
    }
    let mut left = MAX_CONTENT;
    streams.iter().fold(0, |sum: u64, s| {
        sum.saturating_add(stream_work(
            s,
            &p.resources().x_objects,
            forms,
            &mut left,
            MAX_NESTED,
        ))
    })
}

/// `named`: akışın adıyla çağırabildiği nesneler. `forms`: bilinen formlar; kendini çağıran form bir
/// kez sayılır (sonsuz çizim `PATIENCE`a takılır).
fn stream_work(
    s: &Stream<'_>,
    named: &Dict<'_>,
    forms: &mut HashMap<ObjRef, u64>,
    left: &mut usize,
    depth: usize,
) -> u64 {
    let Some(content) = unpacked(s, *left) else {
        return u64::MAX;
    };
    *left -= content.len().min(*left);
    let (mut sum, uses) = tally(&content);
    let Some(depth) = depth.checked_sub(1) else {
        return sum;
    };
    for (name, times) in uses {
        let Some(id) = named.get_ref(&*name) else {
            continue;
        };
        let one = match forms.get(&id) {
            Some(n) => *n,
            None => {
                forms.insert(id, 0);
                let form = named.get::<Stream<'_>>(&*name);
                let form = form.filter(|f| {
                    f.dict()
                        .get::<Name<'_>>("Subtype")
                        .is_some_and(|n| *n == *b"Form")
                });
                let n = form.map_or(0, |f| {
                    let r = f.dict().get::<Dict<'_>>("Resources").unwrap_or_default();
                    let inner = r.get::<Dict<'_>>("XObject").unwrap_or_default();
                    stream_work(&f, &inner, forms, left, depth)
                });
                forms.insert(id, n);
                n
            }
        };
        sum = sum.saturating_add(one.saturating_mul(times));
    }
    sum
}

/// Akışın açılmış hâli; `limit`i aşıyorsa `None`. Açılamayan akış boş sayılır.
fn unpacked(s: &Stream<'_>, limit: usize) -> Option<Vec<u8>> {
    let d = s.dict();
    let mut filters: Vec<Vec<u8>> = vec![];
    for key in ["F", "Filter"] {
        match d.get::<Object<'_>>(key).filter(|_| filters.is_empty()) {
            Some(Object::Name(n)) => filters.push(n.to_vec()),
            Some(Object::Array(a)) => filters.extend(a.iter::<Name<'_>>().map(|n| n.to_vec())),
            _ => {}
        }
    }
    if filters.len() > MAX_FILTERS {
        return None;
    }
    let mut data = s.raw_data().into_owned();
    for f in filters {
        let name = match f.as_slice() {
            b"FlateDecode" | b"Fl" => {
                // hayro başlıksız veriyi de açar.
                let zlib = matches!(data[..], [a, b, ..]
                    if a & 15 == 8 && (u16::from(a) << 8 | u16::from(b)).is_multiple_of(31));
                if !zlib {
                    data.splice(0..0, [0x78, 0x9C]);
                }
                "FlateDecode"
            }
            b"LZWDecode" | b"LZW" => "LZWDecode",
            b"ASCII85Decode" | b"A85" => "ASCII85Decode",
            b"ASCIIHexDecode" | b"AHx" => "ASCIIHexDecode",
            b"RunLengthDecode" | b"RL" => "RunLengthDecode",
            b"Crypt" => continue,
            _ => return Some(vec![]),
        };
        let one = lopdf::Stream::new(lopdf::dictionary! { "Filter" => name }, data);
        data = match one.get_plain_content_with_limit(limit) {
            Err(lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded {
                ..
            })) => return None,
            d => d.unwrap_or_default(),
        };
    }
    (data.len() <= limit).then_some(data)
}

/// Komutların çizilirken tutacağı bellek ve adıyla çağrılan nesneler (kaçar kez). Ölçüldü: boyanan
/// yol en çok 3 KB, harf 500 bayt tutar.
fn tally(content: &[u8]) -> (u64, HashMap<Vec<u8>, u64>) {
    let plain = |c: &u8| !matches!(c, 0 | 9 | 10 | 12 | 13 | 32) && !b"()<>[]{}/%".contains(c);
    let run = |from: usize| {
        let rest = content.get(from..).unwrap_or(&[]);
        &rest[..rest.iter().take_while(|c| plain(c)).count()]
    };
    let (mut paths, mut letters, mut i) = (0u64, 0u64, 0);
    let mut uses: HashMap<Vec<u8>, u64> = HashMap::new();
    let mut name: &[u8] = b"";
    while let Some(c) = content.get(i) {
        match c {
            b'(' => {
                let (from, mut depth) = (i, 0);
                while let Some(c) = content.get(i) {
                    match c {
                        b'\\' => i += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
                letters += (i - from) as u64;
            }
            b'<' if content.get(i + 1) == Some(&b'<') => i += 2,
            b'<' | b'%' => {
                let end = |x: &u8| {
                    if *c == b'<' {
                        *x == b'>'
                    } else {
                        matches!(x, 10 | 13)
                    }
                };
                let n = content[i..]
                    .iter()
                    .position(end)
                    .unwrap_or(content.len() - i);
                letters += if *c == b'<' { n as u64 / 2 } else { 0 };
                i += n + 1;
            }
            b'/' => {
                name = run(i + 1);
                i += 1 + name.len();
            }
            c if plain(c) => {
                let word = run(i);
                i += word.len();
                match word {
                    b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"sh" => {
                        paths += 1;
                    }
                    b"Do" => *uses.entry(unescaped(name)).or_default() += 1,
                    // Satır içi resmin verisi.
                    b"ID" => {
                        let end = |w: &[u8]| matches!(w, [9 | 10 | 13 | 32, b'E', b'I']);
                        let n = content[i..].windows(3).position(end);
                        i = n.map_or(content.len(), |n| i + n + 3);
                    }
                    _ => {}
                }
            }
            _ => i += 1,
        }
    }
    (
        content.len() as u64 * 10 + paths * 3_000 + letters * 500,
        uses,
    )
}

/// Adın `#41` biçiminde yazılmış harfleri çözülmüş hâli.
fn unescaped(name: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (vec![], 0);
    while let Some(c) = name.get(i) {
        let code = name.get(i + 1..i + 3).filter(|_| *c == b'#');
        let code = code.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(*c));
        i += if code.is_some() { 3 } else { 1 };
    }
    out
}

/// Sayfanın en büyük resmi açılınca bellekte yaklaşık kaç bayt tutar. Resimler birer birer açılır;
/// sayfanın belleğini en büyüğü belirler.
fn page_weight(pdf: &Pdf, page: u32, known: &mut HashMap<ObjRef, u64>) -> u64 {
    pdf.pages().get(page as usize).map_or(0, |p| {
        let r = p.resources();
        heaviest([&r.x_objects, &r.patterns], known, MAX_DEPTH)
    })
}

/// `known`: bakılmış nesneler (sayfalar aynı kaynakları paylaşır; kendini içeren form da burada durur).
fn heaviest(parts: [&Dict<'_>; 2], known: &mut HashMap<ObjRef, u64>, depth: usize) -> u64 {
    let Some(depth) = depth.checked_sub(1) else {
        return 0;
    };
    let mut most = 0;
    for part in parts {
        for name in part.keys() {
            let Some(id) = part.get_ref(&*name) else {
                continue;
            };
            let n = match known.get(&id) {
                Some(n) => *n,
                None => {
                    known.insert(id, 0);
                    let n = part.get::<Stream<'_>>(&*name);
                    let n = n.map_or(0, |s| stream_weight(s.dict(), known, depth));
                    known.insert(id, n);
                    n
                }
            };
            most = most.max(n);
        }
    }
    most
}

fn stream_weight(d: &Dict<'_>, known: &mut HashMap<ObjRef, u64>, depth: usize) -> u64 {
    let pixels = |d: &Dict<'_>| {
        let side = |k: &str| d.get::<u32>(k).map_or(0, u64::from);
        side("Width").saturating_mul(side("Height"))
    };
    if d.get::<Name<'_>>("Subtype")
        .is_some_and(|n| *n == *b"Image")
    {
        // Ölçüldü: açılan veri ve RGB'ye çevrilmişi bir süre birlikte durur.
        let line_art = d.get::<bool>("ImageMask") == Some(true);
        let bits = d.get::<u8>("BitsPerComponent").unwrap_or(8);
        let bytes = match u32::from(bits) * components(d) {
            _ if line_art => 1,
            0..=1 => 1,
            2..=24 => 5,
            _ => 11,
        };
        let mask = d.get::<Stream<'_>>("SMask");
        let mask = mask.map_or(0, |m| pixels(m.dict()));
        return pixels(d).saturating_mul(bytes).saturating_add(mask);
    }
    let r = d.get::<Dict<'_>>("Resources").unwrap_or_default();
    let part = |k: &str| r.get::<Dict<'_>>(k).unwrap_or_default();
    heaviest([&part("XObject"), &part("Pattern")], known, depth)
}

/// Resmin renk bileşeni sayısı; anlaşılmıyorsa 3.
fn components(image: &Dict<'_>) -> u32 {
    match image.get::<Object<'_>>("ColorSpace") {
        Some(Object::Name(n)) if *n == *b"DeviceGray" => 1,
        Some(Object::Name(n)) if *n == *b"DeviceCMYK" => 4,
        // `[/ICCBased akış]`: sayı akışın sözlüğündedir.
        Some(Object::Array(a)) => a
            .iter::<Object<'_>>()
            .find_map(|o| o.into_stream()?.dict().get::<u32>("N"))
            .unwrap_or(3)
            .min(32),
        _ => 3,
    }
}

fn draw<'a>(
    pdf: &'a Pdf,
    cache: &RenderCache<'a>,
    page: u32,
    side: f32,
) -> Result<Vec<u8>, ConvertError> {
    let page = pdf.pages().get(page as usize).ok_or(ConvertError::Decode)?;
    let (w, h) = page.render_dimensions();
    // Şerit gibi sayfada kısa kenar sıfıra inmesin.
    let scale = (side / w.max(h).max(1.0)).max(1.0 / w.min(h).max(1.0));
    let scale = scale.min(8000.0 / w.max(h).max(1.0));
    let pixmap = render(
        page,
        cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let (w, h) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
    let rgb = RgbaImage::from_raw(w, h, pixmap.take_rgba8(ImageAlphaType::Alpha))
        .filter(|_| w > 0 && h > 0)
        .map(|p| DynamicImage::ImageRgba8(p).to_rgb8())
        .ok_or(ConvertError::Decode)?;
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&rgb)
        .map_err(|_| ConvertError::Encode)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Dictionary, Document, Object, ObjectId};
    use std::time::Duration;

    /// Her sayfasında `resources`'ın verdiği kaynaklar olan belge.
    fn pdf(resources: impl Fn(&mut Document) -> Vec<Dictionary>) -> Pdf {
        let mut doc = Document::new();
        let tree = doc.new_object_id();
        let kids: Vec<Object> = resources(&mut doc)
            .into_iter()
            .map(|r| {
                let page = dictionary! {
                    "Type" => "Page", "Parent" => tree, "Resources" => r,
                    "MediaBox" => vec![0.into(), 0.into(), 90.into(), 90.into()],
                };
                doc.add_object(page).into()
            })
            .collect();
        let count = kids.len() as i64;
        let node = dictionary! { "Type" => "Pages", "Count" => count, "Kids" => kids };
        doc.objects.insert(tree, node.into());
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", root);
        let mut out = vec![];
        doc.save_to(&mut out).unwrap();
        Pdf::new(out).unwrap()
    }

    fn stream(doc: &mut Document, d: Dictionary) -> ObjectId {
        doc.add_object(lopdf::Stream::new(d, vec![0; 8]))
    }

    fn picture(side: i64, bits: i64) -> Dictionary {
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => side, "Height" => side * 2,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => bits,
        }
    }

    #[test]
    fn a_page_weighs_as_much_as_its_largest_picture() {
        let pdf = pdf(|doc| {
            let line_art = stream(doc, picture(100, 1));
            let mut photo = picture(10, 8);
            photo.set("SMask", stream(doc, picture(50, 8)));
            let photo = stream(doc, photo);
            // Resim, kendini de çağıran bir formun içinde.
            let form = doc.new_object_id();
            let inner = dictionary! { "Fm" => form, "Im" => line_art };
            let d = dictionary! {
                "Type" => "XObject", "Subtype" => "Form",
                "Resources" => dictionary! { "XObject" => inner },
            };
            doc.objects
                .insert(form, lopdf::Stream::new(d, vec![]).into());
            let tile = dictionary! {
                "PatternType" => 1,
                "Resources" => dictionary! { "XObject" => dictionary! { "Im" => photo } },
            };
            let tile = stream(doc, tile);
            vec![
                Dictionary::new(),
                dictionary! { "XObject" => dictionary! { "A" => photo, "B" => line_art } },
                dictionary! { "XObject" => dictionary! { "F" => form } },
                dictionary! { "Pattern" => dictionary! { "P" => tile } },
            ]
        });
        let mut known = HashMap::new();
        let weights: Vec<u64> = (0..5).map(|n| page_weight(&pdf, n, &mut known)).collect();
        assert_eq!(weights, [0, 20_000, 20_000, 1_000 + 5_000, 0]);
    }

    /// Baskıya hazırlanmış (CMYK) resim, aynı boydaki RGB'nin iki katından çok yer tutar.
    #[test]
    fn colours_count() {
        let pdf = pdf(|doc| {
            let icc = stream(doc, dictionary! { "N" => 4 });
            let icc = Object::Array(vec!["ICCBased".into(), icc.into()]);
            let palette = vec!["Indexed".into(), "DeviceRGB".into(), 1.into()];
            [
                ("DeviceGray".into(), 1),
                (palette.into(), 1),
                ("DeviceRGB".into(), 8),
                ("DeviceRGB".into(), 16),
                ("DeviceCMYK".into(), 8),
                (icc, 8),
            ]
            .map(|(space, bits)| {
                let mut d = picture(10, bits);
                d.set("ColorSpace", space);
                let id = stream(doc, d);
                dictionary! { "XObject" => dictionary! { "Im" => id } }
            })
            .to_vec()
        });
        let mut known = HashMap::new();
        let weights = [0, 1, 2, 3, 4, 5].map(|n| page_weight(&pdf, n, &mut known) / 200);
        assert_eq!(weights, [1, 5, 5, 11, 11, 11]);
    }

    /// `N` adlı formu çağırabilen sayfalar. `inner`: form ve onun çağırdığı.
    fn calling(pages: &[&[u8]], inner: impl Fn(&mut Document) -> ObjectId) -> Pdf {
        let mut doc = Document::new();
        let top = inner(&mut doc);
        // Çizilmese de sayfaya yazılır: resmin ağırlığı komutlarınkine eklenir.
        let picture = stream(&mut doc, picture(10, 8));
        let tree = doc.new_object_id();
        let kids: Vec<Object> = pages
            .iter()
            .map(|c| {
                let content = doc.add_object(lopdf::Stream::new(Dictionary::new(), c.to_vec()));
                let page = dictionary! {
                    "Type" => "Page", "Parent" => tree, "Contents" => content,
                    "MediaBox" => vec![0.into(), 0.into(), 90.into(), 90.into()],
                    "Resources" => dictionary! {
                        "XObject" => dictionary! { "N" => top, "Im" => picture },
                    },
                };
                doc.add_object(page).into()
            })
            .collect();
        let node = dictionary! { "Type" => "Pages", "Count" => pages.len() as i64, "Kids" => kids };
        doc.objects.insert(tree, node.into());
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", root);
        let mut file = vec![];
        doc.save_to(&mut file).unwrap();
        Pdf::new(file).unwrap()
    }

    fn form(content: &[u8], next: ObjectId) -> lopdf::Stream {
        let d = dictionary! {
            "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 90.into(), 90.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "N" => next } },
        };
        lopdf::Stream::new(d, content.to_vec())
    }

    /// Her biri sonrakini iki kez çizen `levels` form; ilk ve son sayfa en üsttekini çağırır.
    fn doubling(levels: usize) -> Pdf {
        calling(&[b"/N Do", b"0 0 9 9 re f", b"/#4E Do"], |doc| {
            let last = doc.new_object_id();
            let mut top = doc.add_object(form(b"0 0 9 9 re f", last));
            for _ in 0..levels {
                top = doc.add_object(form(b"/N Do 1 0 0 1 3 3 cm /N Do", top));
            }
            top
        })
    }

    /// Çizimi bitmeyen sayfa ötekileri bekletmez: hazır olan gelir, kalan "çizilemedi" sayılır.
    #[test]
    fn a_page_that_takes_forever_is_given_up() {
        // İki milyon kutu.
        let pdf = doubling(21);
        let work = Work {
            pdf,
            pages: vec![1, 0],
            side: 40.0,
            next: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            gate: Gate::default(),
            most: u64::MAX,
        };
        let (cancel, mut got) = (AtomicBool::new(false), vec![]);
        let ctl = Control::new(&cancel, &|_| {});
        let started = Instant::now();
        work.run(Duration::from_secs(1), &ctl, &mut |n, j| {
            got.push((n, j.is_some()))
        })
        .unwrap();
        assert_eq!(got, [(1, true), (0, false)]);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// Sayısız çizim ya da açılınca büyüyen veri belleği doldurmadan anlaşılır; sayfanın yalnız küçük
    /// resmi eksik kalır.
    #[test]
    fn a_page_with_too_much_to_draw_has_no_picture() {
        // Sayısı 64 bite sığmayan kutu.
        let pdf = doubling(80);
        let mut forms = HashMap::new();
        let work = [0, 1, 2].map(|n| page_work(&pdf, n, &mut forms));
        assert!(work[1] < LIGHT);
        assert_eq!([work[0], work[2]], [u64::MAX; 2]);
        let work = Work {
            pdf,
            pages: vec![0, 1, 2],
            side: 40.0,
            next: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            gate: Gate::default(),
            most: MAX_WORK,
        };
        let (cancel, mut got) = (AtomicBool::new(false), vec![]);
        let ctl = Control::new(&cancel, &|_| {});
        let ready = &mut |n, j: Option<Vec<u8>>| got.push((n, j.is_some()));
        work.run(PATIENCE, &ctl, ready).unwrap();
        got.sort_unstable();
        assert_eq!(got, [(0, false), (1, true), (2, false)]);
    }

    #[test]
    fn packed_drawing_is_opened_within_a_limit() {
        let zip = |d: &[u8]| miniz_oxide::deflate::compress_to_vec_zlib(d, 9);
        let plain = vec![b' '; 100_000];
        let (once, twice) = (zip(&plain), zip(&zip(&plain)));
        let flate = |n: usize| Object::from(vec![Object::from("FlateDecode"); n]);
        for (filter, data) in [
            (flate(1), once.clone()),
            (flate(2), twice),
            ("Fl".into(), once.clone()),
            // Başlıksız.
            (flate(1), once[2..].to_vec()),
            (flate(0), plain),
        ] {
            let mut doc = Document::new();
            let s = lopdf::Stream::new(dictionary! { "Filter" => filter.clone() }, data);
            let s = doc.add_object(s);
            let tree = doc.new_object_id();
            let page = dictionary! {
                "Type" => "Page", "Parent" => tree, "Contents" => s,
                "MediaBox" => vec![0.into(), 0.into(), 90.into(), 90.into()],
            };
            let page = doc.add_object(page);
            let node = dictionary! { "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()] };
            doc.objects.insert(tree, node.into());
            let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
            doc.trailer.set("Root", root);
            let mut file = vec![];
            doc.save_to(&mut file).unwrap();
            let pdf = Pdf::new(file).unwrap();
            let s = pdf.pages()[0].raw().get::<Stream<'_>>("Contents").unwrap();
            let len = |limit: usize| unpacked(&s, limit).map(|d| d.len());
            assert_eq!(
                (len(100_000), len(99_999)),
                (Some(100_000), None),
                "{filter:?}"
            );
        }
    }

    #[test]
    fn drawing_is_counted_without_reading_texts_as_commands() {
        let work = |c: &[u8]| {
            let (sum, mut uses) = tally(c);
            let n = uses.remove(&b"A"[..]).unwrap_or(0);
            assert!(uses.is_empty(), "{uses:?}");
            ((sum - c.len() as u64 * 10) / 3_000, n)
        };
        assert_eq!(work(b"0 0 m 5 5 l S 1 0 0 rg 0 0 5 5 re f* W n"), (2, 0));
        assert_eq!(work(b"q /A Do Q/A Do/#41 Do % S S S /A Do\nB"), (1, 3));
        // Yazının içindekiler komut değildir: 25 harf dört yol kadardır.
        assert_eq!(work(b"(S (S) \\) /A Do S f B b ) Tj"), (4, 0));
        assert_eq!(work(b"<</S/f>> BDC <0041> Tj"), (0, 0));
        assert_eq!(work(b"BI /W 1 ID \x00S S S f /A Do\nEI S"), (1, 0));
        for broken in [&b"(S"[..], b"<", b"/", b"BI ID", b"(\\", b"/A#", b"%"] {
            tally(broken);
        }
    }

    /// Büyükler birbirini bekler, küçükler birlikte girer, hiçbiri aç kalmaz.
    #[test]
    fn large_pages_wait_for_each_other() {
        let gate = Gate::default();
        let (now, most) = (Mutex::new(0u64), Mutex::new(0u64));
        let large = BUDGET / 2 + 1;
        std::thread::scope(|s| {
            for cost in [large, large, 2 * BUDGET, 1, 1, 0, large, 2 * BUDGET] {
                let (gate, now, most) = (&gate, &now, &most);
                s.spawn(move || {
                    gate.pass(cost, || {
                        let sum = {
                            let mut now = now.lock().unwrap();
                            *now += cost;
                            *now
                        };
                        let mut most = most.lock().unwrap();
                        *most = sum.max(*most);
                        drop(most);
                        std::thread::sleep(Duration::from_millis(10));
                        *now.lock().unwrap() -= cost;
                    })
                });
            }
        });
        assert_eq!(*most.lock().unwrap(), 2 * BUDGET);
        assert_eq!(*gate.used.lock().unwrap(), 0);
    }
}
