//! Taranmış PDF'i boyut sınırına sığdırma.
//!
//! Taranmış belgede yer tutan sayfa resimleridir. Yalnızca resim nesneleri yeniden sıkıştırılır;
//! sayfanın geri kalanı (metin katmanı/OCR, vektörler, yazı tipleri, yer imleri, bağlantılar,
//! form alanları, meta veri) aynı nesnelerle yeniden yazılır. Sayfa bütünüyle resme çevrilmez:
//! metin seçilebilir ve aranabilir kalır.
//!
//! Sıra (resim küçültmeyle aynı ilke):
//! 1. Kayıpsız: akışlar daha iyi sıkıştırılır, küçük nesneler nesne akışlarında toplanır,
//!    başvurulmayan nesneler atılır (`doc::lossless`). Sığarsa biter.
//! 2. Kayıplı: uygun resimler (`picture`) JPEG olarak yeniden kodlanır. Her resim için örnek
//!    mozaikte (`metric::Sample`) kalite → boyut ve kalite → SSIMULACRA2 tablosu çıkarılır;
//!    sonra bütün resimlere **aynı algısal puanı** veren kaliteler seçilir ve sınıra sığan en
//!    yüksek puan aranır (sayfalar arasında eşit kalite: fotoğraflı sayfa, yazı sayfasından daha
//!    çok bayt alır). Puan [`MIN_SCORE`] tabanının altına inmez.
//! 3. Çözünürlük: taban tutmuyorsa resimlerin etkin çözünürlüğü bir üst sınıra (dpi) indirilir;
//!    [`MIN_DPI`] altına inilmez. Tabanda puan [`FLOOR_SCORE`]'a kadar düşebilir; o da
//!    sığmazsa `CannotReach` (okunamayacak bir sonuç yazılmaz).
//!
//! Kaynaktaki JPEG, yeniden kodlanmış hâlinden küçükse ya da kazanç çok azsa olduğu gibi kalır.

pub(crate) mod doc;
mod picture;
mod place;
mod rescue;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use image::imageops::FilterType;
use image::DynamicImage;
use lopdf::{Document, Object};
use rayon::prelude::*;

use super::metric::{score, Sample};
use super::search::{Found, MIN_SCORE};
use super::Method;
use crate::{Control, ConvertError};
use picture::Img;

/// Çözünürlüğün inebileceği en düşük değer (2026-12-20, proje sahibi kararı: 150 → 120 dpi).
/// Çok sayfalı taranmış belgelerde sıkı boyut hedeflerine sığmayı artırır; 10 pt ve üstü
/// yazılar okunur kalır, 6–8 pt çok ince yazılarda kenar yumuşaması görülebilir. Tabandaki
/// algısal puan eşiği (`FLOOR_SCORE = 50.0`) değiştirilmedi.
pub(super) const MIN_DPI: f64 = 120.0;
/// Çözünürlük tabanında kabul edilen en düşük algısal puan ("orta" kalite; bozulma görülür ama
/// yazı okunur).
const FLOOR_SCORE: f64 = 50.0;
/// Örnekte denenen JPEG kaliteleri (mozjpeg; 90 ve üstünde renk çözünürlüğü tam).
const GRID: [u8; 9] = [20, 32, 44, 55, 65, 74, 82, 89, 95];
/// Süre bütçesi bittiyse daha seyrek tablo.
const GRID_FAST: [u8; 5] = [25, 45, 65, 82, 95];
/// Bütün resimlerin örneklerinin toplam alanı ve resim başına sınırları.
const SAMPLE_TOTAL: u64 = 8_000_000;
const SAMPLE_MIN: u64 = 250_000;
const SAMPLE_MAX: u64 = 600_000;
/// Tahmin hatası payı: hedeflenen toplam, sınırın bu oranı.
const AIM: f64 = 0.96;
/// Taban puanın tahmini toplamı sınırı en çok bu kadar aşıyorsa tam kodlamayla denetlenir.
const SLACK: f64 = 1.4;
/// Yeni resim akışının sözlüğünün yaklaşık ek yükü (bayt).
const DICT_OVERHEAD: f64 = 64.0;
/// Yeniden kodlamanın kaynağı ancak bu orandan küçükse kaynak JPEG yerine geçer.
const KEEP_RATIO: f64 = 0.97;
/// Aynı anda işlenen resimlerin toplam bellek payı (`memory_of`). Ölçüm: 19 sayfalık 300 dpi
/// renkli taramada bu pay 1,6 GB iken tepe bellek 2,3 GB'tı; 1,5 GB tavanının altında kalmak için.
const MEMORY: usize = 600 * 1024 * 1024;
/// Çözünürlük üst sınırı tahmin edilirken hedeflenen toplam (sınırın oranı): tahmin bir sonraki
/// turda düzeltilir; biraz aşağı nişan almak tur sayısını (süreyi) azaltır.
const AIM_CAP: f64 = 0.9;
/// En çok kaç çözünürlük turu denenir.
const MAX_ROUNDS: usize = 6;
/// Bir çözünürlükte, gerçek boyutlar tahmine göre sınırı aşınca en çok kaç düzeltme yapılır.
const MAX_FIX: usize = 5;

pub(crate) struct Job<'a> {
    pub data: Vec<u8>,
    pub limit: u64,
    /// Belge bilgileri, XMP ve gömülü JPEG'lerin EXIF'i korunsun mu (`Options::keep_metadata`);
    /// varsayılan `false`: `doc::strip_metadata`.
    pub keep_metadata: bool,
    pub deadline: Instant,
    pub ctl: &'a Control<'a>,
}

pub(crate) fn run(job: Job<'_>) -> Result<Found, ConvertError> {
    let Job {
        data,
        limit,
        keep_metadata,
        deadline,
        ctl,
    } = job;
    let progress = Progress::new(ctl);
    let mut doc = doc::load(&data)?;
    drop(data);
    // PDF/A-1 olup olmadığı XMP'den okunur: meta veri atılmadan önce.
    let modern = !doc::is_pdfa1(&doc);
    if !keep_metadata {
        doc::strip_metadata(&mut doc);
    }
    let pages = doc.get_pages().len();
    ctl.check()?;
    progress.set(0.05);

    let placed = place::collect(&doc);
    let images = picture::find(&doc, &placed);
    ctl.check()?;
    progress.set(0.08);

    doc::lossless(&mut doc, ctl, &|f| progress.set(0.08 + 0.12 * f))?;
    let base = doc::save(&mut doc, modern)?;
    ctl.check()?;
    progress.set(0.2);
    if base.len() as u64 <= limit {
        doc::verify(&base, pages)?;
        return Ok(Found {
            bytes: base,
            method: Method::Lossless,
        });
    }
    if images.is_empty() {
        return Err(ConvertError::CannotReach);
    }

    // Uygun resimlerin akışları belgeden alınır (bellekte ikinci kopya olmasın); sonuç yazılırken
    // her biri ya olduğu gibi ya da yeniden kodlanmış hâliyle yerine konur.
    let mut kept = Vec::with_capacity(images.len());
    for img in &images {
        match doc.objects.insert(img.id, Object::Null) {
            Some(Object::Stream(s)) => kept.push(s),
            _ => return Err(ConvertError::Decode),
        }
    }
    let kept_total: usize = kept.iter().map(|s| s.content.len()).sum();
    let fixed = (base.len() - kept_total.min(base.len())) as f64;
    drop(base);
    if fixed >= limit as f64 {
        return Err(ConvertError::CannotReach);
    }

    let mut s = Search {
        doc,
        modern,
        images: images
            .into_iter()
            .zip(kept)
            .map(|(img, stream)| Entry {
                img,
                stream,
                usable: true,
                probe: None,
                prev: None,
                corr: 1.0,
                encoded: None,
            })
            .collect(),
        fixed,
        limit: limit as f64,
        deadline,
        ctl,
        progress: &progress,
    };
    let found = s.run()?;
    doc::verify(&found.bytes, pages)?;
    Ok(found)
}

/// Bu işin iş parçacığı sayısı. Tepe bellek iş parçacığı sayısıyla büyür (her biri bir resim
/// kodlaması ya da puan hesabı tutar); ölçüm: 16 iş parçacığında 1,3–1,7 GB, 8'de ~0,9 GB.
const MAX_THREADS: usize = 8;

/// `run`'ı en çok `MAX_THREADS` iş parçacıklı ayrı bir havuzda çalıştırır.
pub(crate) fn run_limited(job: Job<'_>) -> Result<Found, ConvertError> {
    let n = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(MAX_THREADS);
    match rayon::ThreadPoolBuilder::new().num_threads(n).build() {
        Ok(pool) => pool.install(|| run(job)),
        Err(_) => run(job),
    }
}

/// Geri gitmeyen ilerleme bildirimi (paralel iş parçacıklarından da çağrılabilir). Değer
/// ilerlemese de birkaç saniyede bir yeniden bildirilir: işçiyi izleyen ana süreç uzun süre
/// ilerleme görmezse işi donmuş sayar.
struct Progress<'a> {
    ctl: &'a Control<'a>,
    state: Mutex<(f32, Instant)>,
}

impl<'a> Progress<'a> {
    fn new(ctl: &'a Control<'a>) -> Self {
        Progress {
            ctl,
            state: Mutex::new((0.0, Instant::now())),
        }
    }

    fn set(&self, p: f32) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let p = p.clamp(0.0, 0.97).max(st.0);
        if p < st.0 + 0.002 && st.1.elapsed() < Duration::from_secs(2) {
            return;
        }
        *st = (p, Instant::now());
        (self.ctl.progress)(p);
    }

    fn get(&self) -> f32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).0
    }

    /// Kalan yolun bir kesri: (başlangıç, genişlik). Her aşama kalanın yarısını kullanır;
    /// kaç tur süreceği bilinmese de ilerleme hiç durmaz ve 0,95'i geçmez.
    fn phase(&self) -> (f32, f32) {
        let a = self.get();
        (a, (0.95 - a).max(0.0) / 2.0)
    }
}

struct Entry {
    img: Img,
    /// Kayıpsız adımdan geçmiş özgün akış.
    stream: lopdf::Stream,
    /// Çözülemediyse `false`: olduğu gibi kalır.
    usable: bool,
    probe: Option<Probe>,
    /// Önceki çözünürlük turunun ölçümü: (piksel sayısı, taban puanın tahmini boyutu).
    prev: Option<(f64, f64)>,
    /// Tam resimde ölçülen boyutun örnek tahminine oranı.
    corr: f64,
    /// Son yeniden kodlama: (ölçek, kalite, baytlar).
    encoded: Option<(f64, u8, Vec<u8>)>,
}

/// Bir resmin bir ölçekteki örnek ölçümü.
struct Probe {
    scale: f64,
    width: u32,
    height: u32,
    /// (kalite, tahmini tam boyut, puan); kaliteye göre artan, puanı azalmayan.
    points: Vec<(u8, f64, f64)>,
}

/// Bir resim için seçim: yeniden kodla (ölçek, kalite) ya da olduğu gibi bırak.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pick {
    Keep,
    Encode { scale: f64, q: u8, est: f64 },
}

struct Search<'a> {
    doc: Document,
    modern: bool,
    images: Vec<Entry>,
    /// Uygun resimler dışındaki her şeyin boyutu (kayıpsız adımdan sonra).
    fixed: f64,
    limit: f64,
    deadline: Instant,
    ctl: &'a Control<'a>,
    progress: &'a Progress<'a>,
}

impl Search<'_> {
    fn run(&mut self) -> Result<Found, ConvertError> {
        // Çözünürlük üst sınırı (dpi); `None` = özgün çözünürlük.
        let mut cap: Option<f64> = None;
        for _ in 0..MAX_ROUNDS {
            self.ctl.check()?;
            let floor = !self.can_shrink(cap);
            self.probe_all(cap)?;
            let lowest = if floor { FLOOR_SCORE } else { MIN_SCORE };
            if let Some(found) = self.fit(lowest)? {
                return Ok(found);
            }
            if floor {
                break;
            }
            cap = Some(self.next_cap(cap));
        }
        Err(ConvertError::CannotReach)
    }

    fn out_of_time(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// Bu üst sınırdan sonra çözünürlüğü daha düşürülebilecek resim var mı.
    fn can_shrink(&self, cap: Option<f64>) -> bool {
        cap.is_none_or(|c| c > MIN_DPI * 1.001)
            && self
                .images
                .iter()
                .any(|e| e.usable && e.img.dpi.is_some_and(|d| d > MIN_DPI * 1.01))
    }

    /// Bir resmin `cap` üst sınırındaki ölçeği.
    fn scale_of(img: &Img, cap: Option<f64>) -> f64 {
        match (cap, img.dpi) {
            (Some(c), Some(d)) if d > c => (c / d).max(MIN_DPI / d).min(1.0),
            _ => 1.0,
        }
    }

    /// Ölçeği değişen (ya da hiç ölçülmemiş) resimlerin örnek tablolarını çıkarır.
    fn probe_all(&mut self, cap: Option<f64>) -> Result<(), ConvertError> {
        let span = self.progress.phase();
        let n = self.images.iter().filter(|e| e.usable).count().max(1) as u64;
        let budget = (SAMPLE_TOTAL / n).clamp(SAMPLE_MIN, SAMPLE_MAX);
        let grid: &[u8] = if self.out_of_time() {
            &GRID_FAST
        } else {
            &GRID
        };
        let todo: Vec<usize> = (0..self.images.len())
            .filter(|&i| {
                let e = &self.images[i];
                e.usable
                    && e.probe
                        .as_ref()
                        .is_none_or(|p| (p.scale - Self::scale_of(&e.img, cap)).abs() > 1e-6)
            })
            .collect();
        let total = todo.len().max(1);
        let done = AtomicUsize::new(0);
        let ctl = self.ctl;
        let progress = self.progress;
        let mut results: Vec<(usize, Result<Probe, ConvertError>)> = Vec::with_capacity(todo.len());
        let images = &self.images;
        for chunk in doc::chunks(&todo, |&i| memory_of(&images[i].img), MEMORY) {
            ctl.check()?;
            // 1. Çözme, ölçekleme, örnek mozaik (bellek yoğun; parça içinde paralel).
            let samples: Vec<(usize, Result<Sampled, ConvertError>)> = chunk
                .par_iter()
                .map(|&i| {
                    let e = &images[i];
                    (i, sampled(e, Self::scale_of(&e.img, cap), budget, ctl))
                })
                .collect();
            // 2. Bütün (resim, kalite) çiftleri birlikte: işlemci yoğun, bellek az (yalnızca
            //    mozaikler). Puan hesabının ara belleği iş parçacığı başına ~70 MB'tır.
            let pairs: Vec<(usize, u8)> = samples
                .iter()
                .filter(|(_, r)| r.is_ok())
                .flat_map(|(k, _)| grid.iter().map(move |&q| (*k, q)))
                .collect();
            let refs: std::collections::HashMap<usize, &Sampled> = samples
                .iter()
                .filter_map(|(k, r)| r.as_ref().ok().map(|s| (*k, s)))
                .collect();
            let measured: Vec<(usize, Measured)> = pairs
                .par_iter()
                .map(|&(k, q)| (k, measure(refs[&k], q, ctl)))
                .collect();
            let mut by: std::collections::HashMap<usize, Vec<Measured>> =
                std::collections::HashMap::new();
            for (k, m) in measured {
                by.entry(k).or_default().push(m);
            }
            for (i, r) in samples {
                let r = r.and_then(|sm| {
                    let points = by
                        .remove(&i)
                        .unwrap_or_default()
                        .into_iter()
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(probe_from(&sm, points))
                });
                let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress.set(span.0 + span.1 * k as f32 / total as f32);
                results.push((i, r));
            }
        }
        for (i, r) in results {
            let e = &mut self.images[i];
            match r {
                Ok(p) => {
                    if let Some(old) = e.probe.take() {
                        if let Some(sz) = old_size(&old, MIN_SCORE) {
                            e.prev = Some((f64::from(old.width) * f64::from(old.height), sz));
                        }
                    }
                    e.probe = Some(p);
                }
                Err(ConvertError::Cancelled) => return Err(ConvertError::Cancelled),
                // Çözülemeyen resim olduğu gibi kalır.
                Err(_) => {
                    e.usable = false;
                    e.probe = None;
                }
            }
        }
        Ok(())
    }

    /// Hedef puanla her resmin seçimi.
    fn picks(&self, target: f64) -> Vec<Pick> {
        self.images
            .iter()
            .map(|e| match (&e.probe, e.usable) {
                (Some(p), true) => pick(p, target, e.corr, e.stream.content.len() as f64),
                _ => Pick::Keep,
            })
            .collect()
    }

    /// Seçimlerin tahmini toplam boyutu.
    fn estimate(&self, picks: &[Pick]) -> f64 {
        self.fixed
            + picks
                .iter()
                .zip(&self.images)
                .map(|(p, e)| match p {
                    Pick::Keep => e.stream.content.len() as f64,
                    Pick::Encode { est, .. } => est + DICT_OVERHEAD,
                })
                .sum::<f64>()
    }

    /// `[lowest, 100]` içinde tahmini toplamı `aim`'e sığan en yüksek puan.
    fn best_target(&self, lowest: f64, aim: f64) -> Option<f64> {
        let fits = |t: f64| self.estimate(&self.picks(t)) <= aim;
        if !fits(lowest) {
            return None;
        }
        let (mut lo, mut hi) = (lowest, 100.0);
        if fits(hi) {
            return Some(hi);
        }
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Some(lo)
    }

    /// Bu çözünürlükte sığan sonuç: önce tahminle hedef puan seçilir, resimler tam kodlanır,
    /// gerçek boyutlarla tahmin düzeltilir; sığana kadar (en çok `MAX_FIX` kez) yinelenir.
    fn fit(&mut self, lowest: f64) -> Result<Option<Found>, ConvertError> {
        let mut aim = self.limit * AIM;
        let mut best: Option<(f64, Found)> = None;
        // Örnek tahmini temkinlidir (mozaiğin karo kenarları da bit harcar; taramalarda gerçeğin
        // %10–40 üstü). Taban puan tahminen sınırın az üstündeyse resimler tabanda bir kez tam
        // kodlanır: gerçek boyutlar öğrenilir, çözünürlük boşuna düşürülmez.
        if self.best_target(lowest, aim).is_none() {
            let picks = self.picks(lowest);
            if self.estimate(&picks) <= aim * SLACK {
                self.encode_all(&picks)?;
            }
        }
        for attempt in 0..MAX_FIX {
            let Some(target) = self.best_target(lowest, aim) else {
                break;
            };
            if best.as_ref().is_some_and(|(t, _)| target <= t + 0.5) {
                break;
            }
            let picks = self.picks(target);
            self.encode_all(&picks)?;
            if self.actual(&picks) <= self.limit {
                let bytes = self.assemble(&picks)?;
                if (bytes.len() as f64) <= self.limit {
                    let small = (bytes.len() as f64) < self.limit * 0.85;
                    let method = self.method(&picks);
                    best = Some((target, Found { bytes, method }));
                    // Sınırın çok altında kaldıysa (tahmin temkinli çıktı) ve süre varsa,
                    // düzeltilmiş tahminlerle bir kez daha yüksek puan denenir.
                    if !small || self.out_of_time() || attempt + 1 == MAX_FIX {
                        break;
                    }
                    continue;
                }
                // Sözlük ve nesne akışı farkları: hedefi biraz daha aşağı al.
                aim *= 0.98;
                continue;
            }
            if best.is_some() {
                break;
            }
            aim *= 0.99;
        }
        Ok(best.map(|(_, f)| f))
    }

    fn method(&self, picks: &[Pick]) -> Method {
        let mut out = Method::Lossless;
        for (p, e) in picks.iter().zip(&self.images) {
            if let (Pick::Encode { .. }, Some((scale, _, bytes))) = (p, &e.encoded) {
                if worth(e, bytes.len(), *scale) {
                    if *scale < 1.0 {
                        return Method::Resized;
                    }
                    out = Method::Lossy;
                }
            }
        }
        out
    }

    /// Seçilen resimleri tam boyutta kodlar (önbellekte aynı ölçek ve kalite varsa atlar) ve
    /// gerçek boyutla tahmin düzeltmesini günceller.
    fn encode_all(&mut self, picks: &[Pick]) -> Result<(), ConvertError> {
        let span = self.progress.phase();
        let todo: Vec<usize> = picks
            .iter()
            .enumerate()
            .filter_map(|(i, p)| match *p {
                Pick::Encode { scale, q, .. } => {
                    let cached = self.images[i]
                        .encoded
                        .as_ref()
                        .is_some_and(|(s, cq, _)| (*s - scale).abs() < 1e-9 && *cq == q);
                    (!cached).then_some(i)
                }
                Pick::Keep => None,
            })
            .collect();
        let total = todo.len().max(1);
        let done = AtomicUsize::new(0);
        let ctl = self.ctl;
        let progress = self.progress;
        let images = &self.images;
        let mut results = Vec::with_capacity(todo.len());
        for chunk in doc::chunks(&todo, |&i| memory_of(&images[i].img), MEMORY) {
            ctl.check()?;
            let part: Vec<(usize, Result<Vec<u8>, ConvertError>)> = chunk
                .par_iter()
                .map(|&i| {
                    let Pick::Encode { scale, q, .. } = picks[i] else {
                        unreachable!("yalnızca kodlanacaklar")
                    };
                    let r = full_encode(&images[i], scale, q, ctl);
                    let k = done.fetch_add(1, Ordering::Relaxed) + 1;
                    progress.set(span.0 + span.1 * k as f32 / total as f32);
                    (i, r)
                })
                .collect();
            results.extend(part);
        }
        for (i, r) in results {
            let bytes = match r {
                Ok(b) => b,
                Err(ConvertError::Cancelled) => return Err(ConvertError::Cancelled),
                Err(e) => return Err(e),
            };
            let Pick::Encode { scale, q, est } = picks[i] else {
                continue;
            };
            let e = &mut self.images[i];
            // Tahmin `corr` ile çarpılmıştı; ham tahmine göre oranı öğren.
            let raw = est / e.corr;
            if raw > 0.0 {
                e.corr = (bytes.len() as f64 / raw).clamp(0.5, 2.0);
            }
            e.encoded = Some((scale, q, bytes));
        }
        Ok(())
    }

    /// Seçimlerin gerçek toplam boyutu (kodlanmış baytlarla).
    fn actual(&self, picks: &[Pick]) -> f64 {
        self.fixed
            + picks
                .iter()
                .zip(&self.images)
                .map(|(p, e)| match p {
                    Pick::Keep => e.stream.content.len() as f64,
                    Pick::Encode { .. } => match &e.encoded {
                        Some((scale, _, b)) if worth(e, b.len(), *scale) => {
                            b.len() as f64 + DICT_OVERHEAD
                        }
                        // Yeniden kodlama kazanç getirmediyse kaynak kalır.
                        _ => e.stream.content.len() as f64,
                    },
                })
                .sum::<f64>()
    }

    /// Belgeyi seçimlerle yazar.
    fn assemble(&mut self, picks: &[Pick]) -> Result<Vec<u8>, ConvertError> {
        self.ctl.check()?;
        for (p, e) in picks.iter().zip(&self.images) {
            let obj = match (p, &e.encoded) {
                (Pick::Encode { .. }, Some((scale, _, bytes))) if worth(e, bytes.len(), *scale) => {
                    let (w, h) = scaled(e.img.width, e.img.height, *scale);
                    Object::Stream(picture::replaced(&e.img, &e.stream, bytes.clone(), w, h))
                }
                _ => Object::Stream(e.stream.clone()),
            };
            self.doc.objects.insert(e.img.id, obj);
        }
        let out = doc::save(&mut self.doc, self.modern);
        // Belgede bellek ikiye katlanmasın: akışlar yeniden yer tutuculara döner.
        for e in &self.images {
            self.doc.objects.insert(e.img.id, Object::Null);
        }
        let out = out?;
        self.ctl.check()?;
        Ok(out)
    }

    /// Sonraki çözünürlük üst sınırı: taban puanda tahmini toplamı sınıra sığdıran en yüksek dpi.
    /// Boyut ≈ k · pikselᵃ; `a` resim başına son iki ölçümden öğrenilir (yoksa 0,85: küçülen
    /// resimde piksel başına ayrıntı artar, boyut pikselle orantılıdan yavaş düşer).
    fn next_cap(&self, cap: Option<f64>) -> f64 {
        let aim = self.limit * AIM_CAP;
        let max_dpi = self
            .images
            .iter()
            .filter_map(|e| e.img.dpi)
            .fold(MIN_DPI, f64::max);
        let current = cap.unwrap_or(max_dpi).min(max_dpi);
        let total = |c: f64| -> f64 {
            self.fixed
                + self
                    .images
                    .iter()
                    .map(|e| {
                        let keep = e.stream.content.len() as f64;
                        let Some(p) = e.probe.as_ref().filter(|_| e.usable) else {
                            return keep;
                        };
                        let Some(now) = old_size(p, MIN_SCORE) else {
                            return keep;
                        };
                        let now = now * e.corr;
                        let px_now = f64::from(p.width) * f64::from(p.height);
                        let s = Self::scale_of(&e.img, Some(c));
                        let (w, h) = scaled(e.img.width, e.img.height, s);
                        let px = f64::from(w) * f64::from(h);
                        let a = match e.prev {
                            Some((px0, sz0)) if px0 > px_now * 1.05 && sz0 > now / e.corr => {
                                ((sz0 / (now / e.corr)).ln() / (px0 / px_now).ln()).clamp(0.4, 1.2)
                            }
                            _ => 0.85,
                        };
                        let est = now * (px / px_now).powf(a);
                        if s >= 1.0 {
                            est.min(keep)
                        } else {
                            est
                        }
                    })
                    .sum::<f64>()
        };
        let (mut lo, mut hi) = (MIN_DPI, current * 0.95);
        if hi <= lo || total(lo) > aim {
            return MIN_DPI;
        }
        if total(hi) <= aim {
            return hi;
        }
        for _ in 0..30 {
            let mid = (lo + hi) / 2.0;
            if total(mid) <= aim {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

/// Yeniden kodlanmış resim kaynağın yerine geçmeli mi.
fn worth(e: &Entry, len: usize, scale: f64) -> bool {
    scale < 1.0 || (len as f64) < e.stream.content.len() as f64 * KEEP_RATIO
}

/// Çözülmüş resmin ve ara kopyalarının yaklaşık bellek maliyeti.
/// Ölçüm: çözülmüş resim (1×), JPEG çözücünün ara belleği (~1×), küçültmenin kayan noktalı ara
/// tamponu (~2×), mozjpeg'in katsayı belleği ve çıktısı (~1×): toplam ~6 kat. JPEG 2000 çözücüsü
/// bileşenleri kayan noktalı tutar: ~4 kat daha (archive.org belgesinde tepe 1,0 GB ölçüldü).
fn memory_of(img: &Img) -> usize {
    let comps = if img.gray { 1 } else { 3 };
    let factor = match img.source {
        picture::Source::Jpx { .. } => 10,
        _ => 6,
    };
    (img.width as usize)
        .saturating_mul(img.height as usize)
        .saturating_mul(comps)
        .saturating_mul(factor)
}

fn scaled(w: u32, h: u32, scale: f64) -> (u32, u32) {
    if scale >= 1.0 {
        return (w, h);
    }
    let nw = (f64::from(w) * scale).round().max(1.0) as u32;
    let nh = (f64::from(h) * scale).round().max(1.0) as u32;
    (nw.min(w), nh.min(h))
}

/// Resmi çözer ve ölçeğe getirir.
fn load(e: &Entry, scale: f64) -> Result<DynamicImage, ConvertError> {
    let img = picture::decode(&e.img, &e.stream)?;
    if scale >= 1.0 {
        return Ok(img);
    }
    let (w, h) = scaled(e.img.width, e.img.height, scale);
    Ok(img.resize_exact(w, h, FilterType::Lanczos3))
}

/// Bir resmin bir ölçekteki örnek mozaiği.
struct Sampled {
    scale: f64,
    width: u32,
    height: u32,
    reference: DynamicImage,
    /// Resmin alanının örneğin alanına oranı.
    ratio: f64,
}

fn sampled(e: &Entry, scale: f64, budget: u64, ctl: &Control<'_>) -> Result<Sampled, ConvertError> {
    ctl.check()?;
    let img = load(e, scale)?;
    let (width, height) = (img.width(), img.height());
    let sample = Sample::plan(width, height, budget);
    Ok(Sampled {
        scale,
        width,
        height,
        reference: sample.take(&img),
        ratio: sample.ratio(),
    })
}

/// Örnekte bir kalite denemesinin sonucu: (kalite, tahmini tam boyut, puan).
type Measured = Result<(u8, f64, f64), ConvertError>;

/// Örnekte bir kalite: (kalite, tahmini tam boyut, puan).
fn measure(s: &Sampled, q: u8, ctl: &Control<'_>) -> Measured {
    ctl.check()?;
    let bytes = picture::encode(&s.reference, q)?;
    let decoded = super::codec::decode(&bytes, pf_core::Format::Jpeg)?;
    Ok((
        q,
        bytes.len() as f64 * s.ratio,
        score(&s.reference, &decoded),
    ))
}

fn probe_from(s: &Sampled, mut points: Vec<(u8, f64, f64)>) -> Probe {
    points.sort_by_key(|p| p.0);
    // Puan kaliteyle azalmaz kabul edilir (ölçüm gürültüsü düzeltilir).
    let mut best = f64::NEG_INFINITY;
    for p in points.iter_mut() {
        best = best.max(p.2);
        p.2 = best;
    }
    Probe {
        scale: s.scale,
        width: s.width,
        height: s.height,
        points,
    }
}

/// Hedef puana ulaşan en düşük kalite (iki ölçüm arasında doğrusal ara değer) ve tahmini boyutu
/// (geometrik ara değer). Hedef tablonun üstündeyse en yüksek kalite.
fn interpolate(points: &[(u8, f64, f64)], target: f64) -> Option<(u8, f64)> {
    let first = points.first()?;
    if first.2 >= target {
        return Some((first.0, first.1));
    }
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b.2 >= target {
            let t = if b.2 > a.2 {
                ((target - a.2) / (b.2 - a.2)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let q = (f64::from(a.0) + t * f64::from(b.0 - a.0)).ceil() as u8;
            let size = a.1.max(1.0).powf(1.0 - t) * b.1.max(1.0).powf(t);
            return Some((q.clamp(a.0, b.0), size));
        }
    }
    let last = points.last()?;
    Some((last.0, last.1))
}

/// Örnek tablosundan taban puanın tahmini boyutu (düzeltmesiz).
fn old_size(p: &Probe, target: f64) -> Option<f64> {
    interpolate(&p.points, target).map(|(_, s)| s)
}

fn pick(p: &Probe, target: f64, corr: f64, keep: f64) -> Pick {
    let Some((q, size)) = interpolate(&p.points, target) else {
        return Pick::Keep;
    };
    let est = size * corr;
    if p.scale >= 1.0 && est >= keep * KEEP_RATIO {
        return Pick::Keep;
    }
    Pick::Encode {
        scale: p.scale,
        q,
        est,
    }
}

fn full_encode(e: &Entry, scale: f64, q: u8, ctl: &Control<'_>) -> Result<Vec<u8>, ConvertError> {
    ctl.check()?;
    let img = load(e, scale)?;
    ctl.check()?;
    picture::encode(&img, q)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_reaches_the_target() {
        let pts = [(20, 1000.0, 40.0), (50, 4000.0, 60.0), (80, 9000.0, 80.0)];
        let (q, s) = interpolate(&pts, 70.0).unwrap();
        assert_eq!(q, 65);
        assert!(s > 4000.0 && s < 9000.0);
        // Tablonun altı ve üstü.
        assert_eq!(interpolate(&pts, 10.0), Some((20, 1000.0)));
        assert_eq!(interpolate(&pts, 95.0), Some((80, 9000.0)));
    }

    #[test]
    fn scaled_keeps_aspect() {
        assert_eq!(scaled(1200, 1500, 0.5), (600, 750));
        assert_eq!(scaled(1200, 1500, 1.0), (1200, 1500));
    }
}
