//! Bulanık deneme: PDF'leri nesne ya da bayt düzeyinde bozar, sayfa aracından geçirir; panik, donma ve
//! kendi içinde tutarsız çıktıyı sayar. `bulanik_pdf <tur> <tohum> <pdf…>`; sorunlu dosyalar
//! `PF_FUZZ_OUT` klasörüne.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use lopdf::{Dictionary, Document, Object, ObjectId};
use pf_convert::pdf_pages::{assemble, info, thumbnails, Mode, PageRef};
use pf_convert::{Control, Options};

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Aracın baktığı anahtarlar: rastgele sözlüğe rastgele değerle konur.
const KEYS: &[&str] = &[
    "Type",
    "Subtype",
    "Parent",
    "Kids",
    "Count",
    "Annots",
    "Resources",
    "MediaBox",
    "Rotate",
    "Contents",
    "Dest",
    "A",
    "AA",
    "D",
    "S",
    "Next",
    "First",
    "Last",
    "Prev",
    "P",
    "K",
    "Pg",
    "MCID",
    "Obj",
    "T",
    "FT",
    "V",
    "DA",
    "AP",
    "N",
    "Names",
    "Nums",
    "OCGs",
    "Order",
    "Length",
    "Filter",
    "Rect",
    "XObject",
    "Font",
    "CharProcs",
    "Stm",
    "ID",
    "Fields",
    "AF",
    "UF",
    "EF",
    "EmbeddedFiles",
    "Dests",
    "OpenAction",
    "JavaScript",
    "OC",
    "Metadata",
    "PageMode",
    "PageLabels",
    "ColorSpace",
    "Width",
    "SMask",
    "RoleMap",
    "ClassMap",
    "NS",
    "URI",
    "Base",
    "ViewerPreferences",
    "XFA",
];

fn value(r: &mut Rng, ids: &[ObjectId]) -> Object {
    let any = |r: &mut Rng| Object::Reference(ids[r.next(ids.len())]);
    match r.next(12) {
        0 => Object::Null,
        1 => Object::Integer([-1, 0, 1, 90, 45, 1 << 40, i64::MIN][r.next(7)]),
        2 => Object::Real([0.0, -1.5, 1e300, f64::MAX][r.next(4)]),
        3 => Object::Name(KEYS[r.next(KEYS.len())].into()),
        4 => Object::string_literal(vec![r.next(256) as u8; r.next(40)]),
        5 => Object::Array((0..r.next(6)).map(|_| any(r)).collect()),
        6 => {
            let mut d = Dictionary::new();
            for _ in 0..r.next(4) {
                let v = any(r);
                d.set(KEYS[r.next(KEYS.len())], v);
            }
            Object::Dictionary(d)
        }
        _ => any(r),
    }
}

/// Nesnenin içinde rastgele bir yere iner ve orayı değiştirir.
fn poke(o: &mut Object, r: &mut Rng, ids: &[ObjectId]) {
    let deeper = r.next(3) > 0;
    match o {
        Object::Stream(s) => {
            if r.next(4) == 0 && !s.content.is_empty() {
                let at = r.next(s.content.len());
                s.content[at] = r.next(256) as u8;
                return;
            }
            poke_dict(&mut s.dict, r, ids);
        }
        Object::Dictionary(d) => poke_dict(d, r, ids),
        Object::Array(a) if !a.is_empty() && deeper => {
            let at = r.next(a.len());
            poke(&mut a[at], r, ids);
        }
        Object::Array(a) if r.next(2) == 0 => a.push(value(r, ids)),
        _ => *o = value(r, ids),
    }
}

fn poke_dict(d: &mut Dictionary, r: &mut Rng, ids: &[ObjectId]) {
    let keys: Vec<Vec<u8>> = d.iter().map(|(k, _)| k.clone()).collect();
    match (r.next(6), keys.is_empty()) {
        (0, _) | (_, true) => d.set(KEYS[r.next(KEYS.len())], value(r, ids)),
        (1, _) => {
            d.remove(&keys[r.next(keys.len())]);
        }
        _ => {
            if let Ok(v) = d.get_mut(&keys[r.next(keys.len())]) {
                poke(v, r, ids);
            }
        }
    }
}

fn mutate(seed: &[u8], r: &mut Rng) -> Vec<u8> {
    let mut bytes = seed.to_vec();
    if r.next(4) > 0 {
        let doc = Document::load_mem(seed).ok();
        if let Some(mut doc) = doc.filter(|d| !d.objects.is_empty()) {
            let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
            for _ in 0..1 + r.next(6) {
                let id = ids[r.next(ids.len())];
                if let Some(o) = doc.objects.get_mut(&id) {
                    poke(o, r, &ids);
                }
            }
            let mut out = Vec::new();
            if doc.save_to(&mut out).is_ok() {
                bytes = out;
            }
        }
    }
    for _ in 0..[0, 0, 1, 3, 12][r.next(5)] {
        let at = r.next(bytes.len());
        match r.next(4) {
            0 => bytes[at] = r.next(256) as u8,
            1 => {
                let end = (at + r.next(400)).min(bytes.len());
                bytes.drain(at..end);
            }
            2 => {
                let end = (at + r.next(400)).min(bytes.len());
                let part = bytes[at..end].to_vec();
                bytes.splice(at..at, part);
            }
            _ if r.next(20) == 0 => bytes.truncate(at.max(64)),
            _ => bytes[at] = b"0123456789<>[]()/ R"[r.next(19)],
        }
        if bytes.len() < 64 {
            break;
        }
    }
    bytes
}

/// Çıktıdaki her başvuru bir nesneye gitmeli, istenen kadar sayfa olmalı.
fn check(file: &Path, pages: usize) -> Result<(), String> {
    let doc = Document::load(file).map_err(|e| format!("çıktı açılmıyor: {e}"))?;
    let found = doc.get_pages().len();
    if found != pages {
        return Err(format!("{found} sayfa, {pages} bekleniyordu"));
    }
    fn walk(o: &Object, doc: &Document) -> Result<(), String> {
        match o {
            Object::Reference(id) if !doc.has_object(*id) => Err(format!("boşa başvuru {id:?}")),
            Object::Array(a) => a.iter().try_for_each(|o| walk(o, doc)),
            Object::Dictionary(d) => d.iter().try_for_each(|(_, o)| walk(o, doc)),
            Object::Stream(s) => s.dict.iter().try_for_each(|(_, o)| walk(o, doc)),
            _ => Ok(()),
        }
    }
    doc.objects.values().try_for_each(|o| walk(o, &doc))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let rounds: usize = a[0].parse().unwrap();
    let mut rng = Rng(a[1].parse::<u64>().unwrap() * 0x9E37_79B9 + 1);
    let seeds: Vec<Vec<u8>> = a[2..].iter().map(|p| std::fs::read(p).unwrap()).collect();
    let bad = PathBuf::from(std::env::var_os("PF_FUZZ_OUT").expect("PF_FUZZ_OUT"));
    let dir = std::env::temp_dir().join(format!("bulanik-pdf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, good) = (dir.join("a.pdf"), dir.join("saglam.pdf"));
    std::fs::write(&good, &seeds[0]).unwrap();

    static PANICS: AtomicUsize = AtomicUsize::new(0);
    static ROUND: Mutex<Option<(usize, Instant)>> = Mutex::new(None);
    std::panic::set_hook(Box::new(|i| {
        PANICS.fetch_add(1, Ordering::Relaxed);
        eprintln!("PANIK {}", i.location().unwrap());
    }));
    let (watched, stuck) = (src.clone(), bad.join(format!("donma-{}.pdf", a[1])));
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        if let Some((round, since)) = *ROUND.lock().unwrap() {
            if since.elapsed() > Duration::from_secs(60) {
                let _ = std::fs::copy(&watched, &stuck);
                println!("DONMA: {round}. tur, {}", stuck.display());
                std::process::exit(3);
            }
        }
    });

    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    let mut slowest = 0;
    let mut abandoned = false;
    for round in 0..rounds {
        let data = mutate(&seeds[rng.next(seeds.len())], &mut rng);
        std::fs::write(&src, &data).unwrap();
        *ROUND.lock().unwrap() = Some((round, Instant::now()));
        let start = Instant::now();
        let panics = PANICS.load(Ordering::Relaxed);
        let mut fault = None;
        let key = match info(&src) {
            Err(e) => format!("açılmadı: {}", e.code()),
            Ok(i) => {
                let n = i.pages.len();
                let mut pages: Vec<PageRef> = if rng.next(3) == 0 {
                    (0..n.min(40))
                        .map(|page| PageRef {
                            source: 0,
                            page,
                            rotate: 0,
                        })
                        .collect()
                } else {
                    (0..1 + rng.next(6))
                        .map(|_| PageRef {
                            source: 0,
                            page: rng.next(n),
                            rotate: 90 * rng.next(4) as i32,
                        })
                        .collect()
                };
                if rng.next(4) == 0 {
                    pages.push(PageRef {
                        source: 1,
                        page: 0,
                        rotate: 0,
                    });
                }
                let mode = [Mode::Single, Mode::Single, Mode::Each][rng.next(3)];
                let out_dir = dir.join("cikti");
                std::fs::create_dir_all(&out_dir).unwrap();
                let opts = Options {
                    out_dir: Some(out_dir.clone()),
                    keep_metadata: rng.next(4) == 0,
                    ..Options::default()
                };
                let r = assemble(&[src.clone(), good.clone()], &[], &pages, mode, &opts, &ctl);
                let key = match r {
                    Err(e) => {
                        if std::fs::read_dir(&out_dir).unwrap().next().is_some() {
                            fault = Some("yarım dosya".to_string());
                        }
                        format!("yazılmadı: {}", e.code())
                    }
                    Ok(o) => {
                        let each = if o.dir.is_some() { 1 } else { pages.len() };
                        fault = o.files.iter().find_map(|f| {
                            let e = check(f, each).err()?;
                            let _ =
                                std::fs::copy(f, bad.join(format!("{}-{round}-cikti.pdf", a[1])));
                            Some(e)
                        });
                        "tamam".to_string()
                    }
                };
                std::fs::remove_dir_all(&out_dir).unwrap();
                if rng.next(8) == 0 {
                    let first: Vec<u32> = i.pages.iter().filter_map(|p| p.thumb).take(2).collect();
                    let drawing = Instant::now();
                    let _ = thumbnails(&src, &first, 120, &ctl, &mut |_, _| {});
                    abandoned = drawing.elapsed() > Duration::from_secs(15);
                }
                key
            }
        };
        *ROUND.lock().unwrap() = None;
        let ms = start.elapsed().as_millis();
        slowest = slowest.max(ms);
        if PANICS.load(Ordering::Relaxed) > panics {
            fault = fault.or(Some("panik".into()));
        }
        if let Some(f) = &fault {
            println!("{round}: {f}");
            std::fs::write(bad.join(format!("{}-{round}.pdf", a[1])), &data).unwrap();
        }
        let key = fault.map_or(key, |f| {
            format!("SORUN {}", f.split(' ').next().unwrap_or_default())
        });
        *count.entry(key).or_default() += 1;
        if abandoned {
            // Bırakılan çizim arkada sürer ve bellek yer (uygulamada süreç kapanır): tur burada biter.
            println!("{round}: önizleme bırakıldı, deneme burada bitti");
            std::fs::write(bad.join(format!("{}-{round}-cizim.pdf", a[1])), &data).unwrap();
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("{count:?}, en yavaş {slowest} ms");
}
