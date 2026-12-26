//! Sınıra sığan en iyi sonucun aranması.
//!
//! Ölçek 1'den başlanır. Her ölçekte:
//! - PNG: önce kayıpsız, sonra 256 renk denenir.
//! - JPEG/WebP/AVIF: sınıra sığan en yüksek kalite aranır.
//!
//! Sığan sonuç algısal ölçüde [`MIN_SCORE`] ve üstündeyse ("iyi") arama biter. Değilse,
//! bu eşiği tutturan kalitenin o ölçekte ne kadar yer tuttuğu tahmin edilir ve çözünürlük
//! o tahmine göre küçültülür (piksel sayısı ile boyut arasındaki ilişki son iki ölçekten
//! öğrenilir). En kısa kenar 320 piksele inince eşik aranmaz: sığan en iyi kalite alınır.
//!
//! Eşiği tutturan sonuç ekranı doldurmayacak kadar küçük kaldıysa ([`SCREEN_PX`]), yolda bulunan
//! daha büyük ama daha düşük kaliteli sonuçlarla ekran boyunda karşılaştırılır (`Search::pick`).
//!
//! Kalite araması örnek mozaik üzerinde yapılır (`metric::Sample`); her adımda birkaç kalite
//! değeri paralel denenir. Bulunan değer tam resimle doğrulanır; tahmin tutmazsa düzeltilir.
//!
//! Süre bütçesi dolunca iyileştirme adımları atlanır ve o ana kadar sığan en iyi sonuç
//! alınır. Hiç sığan yoksa arama, daha hızlı ilerleyen kaba adımlarla sürer.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use image::imageops::FilterType;
use image::DynamicImage;
use pf_core::Format;
use rayon::prelude::*;

use super::codec::{self, Lossy, Png, Q_MAX, Q_MIN, WEBP_MAX_SIDE};
use super::metric::{score, Sample};
use super::Method;
use crate::{Control, ConvertError};

/// "Gözle belirgin bozulma" eşiği (SSIMULACRA2). Bunun altına düşecek kalite yerine
/// çözünürlük küçültülür.
///
/// Ölçeğin anlamı (Cloudinary): 90 gözle ayırt edilemez, 80 çok yüksek, 70 yüksek
/// ("karşılaştırmadan fark edilmesi zor"), 50 orta, 30 düşük. Bozulmanın göze çarpmaya
/// başladığı bölge 50 ile 70 arasıdır; 65 bunun üst yarısındadır. Gerçek fotoğraflarda
/// mozjpeg kalite 70 ≈ 63–66, 75 ≈ 69–71 verir: eşik, JPEG'i ~72'nin altına indirmez.
///
/// 50/60/65/70 eşikleri aynı dosyalarla denendi (sınır 1 MB): 36 MP fotoğraf 50'de
/// 4406² / 51 puan, 60'ta 4118² / 60, 65'te 3684² / 67, 70'te 3217² / 73. 70, yarı saydam
/// bir PNG'de 256 renkli sonucu reddedip çözünürlüğü yarıya indiriyordu; 65 iki yanı
/// dengeliyor.
pub(super) const MIN_SCORE: f64 = 65.0;
/// Küçültmede en kısa kenarın inebileceği en küçük değer.
pub(super) const MIN_SIDE: u32 = 320;
/// Ekranı dolduran boy. Bundan küçük sonuç ekranda büyütülerek gösterilir ve küçültmenin sildiği
/// ayrıntı görülür; büyük sonuçta görülmez.
const SCREEN_PX: f64 = 1_600_000.0;
/// Ekran boyundaki karşılaştırmada eşiği tutturan sonuca tanınan pay: yakınlaştırınca bozulması
/// görülen daha büyük resim, ancak ekranda belirgin biçimde daha iyiyse seçilir.
const CLEAN_BONUS: f64 = 5.0;
/// En çok kaç ölçek denenir.
const MAX_STEPS: usize = 12;
/// Örnek mozaiğin alanı. AVIF kodlaması ~10 kat yavaş olduğundan örneği küçük.
const SAMPLE_PX: u64 = 1_600_000;
const SAMPLE_PX_AVIF: u64 = 600_000;
/// Bir arama adımında paralel denenen kalite değeri sayısı.
const PARALLEL: usize = 3;
/// Yeni ölçek hesaplanırken hedeflenen boyut (sınırın oranı), tahmin hatasına pay.
const AIM: f64 = 0.93;

pub(crate) struct Job<'a> {
    pub image: DynamicImage,
    pub avif_exif: Option<&'a [u8]>,
    pub to: Format,
    pub limit: u64,
    pub deadline: Instant,
    pub start: Instant,
    pub ctl: &'a Control<'a>,
}

pub(crate) struct Found {
    pub bytes: Vec<u8>,
    pub method: Method,
}

struct Cand {
    bytes: Vec<u8>,
    scale: f64,
    lossless: bool,
    /// Algısal ölçü eşiği geçti (ya da kayıpsız).
    good: bool,
}

impl Cand {
    /// Tercih sırası: iyi olan, sonra büyük ölçek, sonra büyük dosya (daha yüksek kalite).
    fn rank(&self) -> (bool, f64, bool, usize) {
        (self.good, self.scale, self.lossless, self.bytes.len())
    }
}

pub(crate) fn run(job: Job<'_>) -> Result<Found, ConvertError> {
    // 8 bitlik kaynak kopyalanmaz (36 MP'lik resim 108 MB'tır).
    let converted = to_8bit(&job.image);
    let mut s = Search {
        job: &job,
        img8: converted.as_ref().unwrap_or(&job.image),
        found: Vec::new(),
        shown: Cell::new(0.1),
    };
    s.run()?;
    let best = s.pick()?.ok_or(ConvertError::CannotReach)?;
    let method = if best.scale < 1.0 {
        Method::Resized
    } else if best.lossless {
        Method::Lossless
    } else {
        Method::Lossy
    };
    Ok(Found {
        bytes: best.bytes,
        method,
    })
}

struct Search<'a> {
    job: &'a Job<'a>,
    /// Kayıplı adımlar ve küçültme için 8 bitlik hâl.
    img8: &'a DynamicImage,
    /// Sınıra sığan sonuçlar.
    found: Vec<Cand>,
    shown: Cell<f32>,
}

/// Bir ölçekte iyi sonuç bulunamadığında: iyi kalitenin o ölçekte tahmini boyutu.
type Needed = Option<f64>;

impl Search<'_> {
    fn run(&mut self) -> Result<(), ConvertError> {
        let (w, h) = (self.img8.width(), self.img8.height());
        let short = w.min(h);
        let mut floor = if short > MIN_SIDE {
            f64::from(MIN_SIDE) / f64::from(short)
        } else {
            1.0
        };
        let mut scale = 1.0f64;
        if self.job.to == Format::Webp && w.max(h) > WEBP_MAX_SIDE {
            scale = f64::from(WEBP_MAX_SIDE) / f64::from(w.max(h));
            floor = floor.min(scale);
        }
        // (piksel sayısı, iyi kalitenin tahmini boyutu)
        let mut history: Vec<(f64, f64)> = Vec::new();
        for step in 0..MAX_STEPS {
            self.job.ctl.check()?;
            let at_floor = scale <= floor * 1.0001;
            let needed = self.at_scale(scale, at_floor)?;
            self.tick();
            if self.best().is_some_and(|b| b.good) || at_floor {
                break;
            }
            if self.out_of_time() && !self.found.is_empty() {
                break;
            }
            let pixels = f64::from(w) * f64::from(h) * scale * scale;
            let needed = needed.unwrap_or(self.job.limit as f64 * 2.0);
            history.push((pixels, needed));
            scale = next_scale(&history, self.job.limit as f64, scale, w, h).max(floor);
            if step + 2 == MAX_STEPS {
                // Son deneme her durumda en küçük ölçekte yapılır.
                scale = floor;
            }
        }
        self.refine(&history, w, h)
    }

    /// Son küçültme fazla kaçtıysa (iyi sonuç sınırın %85'inden küçük; çoğunlukla PNG'de,
    /// çünkü PNG'nin boyutu bir ölçekte kaliteyle ayarlanamaz), son iki ölçekten öğrenilen
    /// ilişkiyle bir kez daha büyük bir ölçek denenir.
    fn refine(&mut self, history: &[(f64, f64)], w: u32, h: u32) -> Result<(), ConvertError> {
        let limit = self.job.limit as f64;
        let (Some(&(missed_px, missed)), Some(best)) = (history.last(), self.best()) else {
            return Ok(());
        };
        let size = best.bytes.len() as f64;
        if !best.good || best.scale >= 1.0 || size >= limit * 0.85 || self.out_of_time() {
            return Ok(());
        }
        let area = f64::from(w) * f64::from(h);
        let points = [(missed_px, missed), (area * best.scale * best.scale, size)];
        let up = target_scale(&points, limit, w, h).min((missed_px / area).sqrt() * 0.98);
        if up > best.scale * 1.03 {
            self.at_scale(up, false)?;
        }
        Ok(())
    }

    fn at_scale(&mut self, scale: f64, at_floor: bool) -> Result<Needed, ConvertError> {
        let img8 = self.img8;
        let img = if scale >= 1.0 {
            None
        } else {
            let (w, h) = scaled_size(img8.width(), img8.height(), scale);
            Some(img8.resize_exact(w, h, FilterType::Lanczos3))
        };
        self.job.ctl.check()?;
        match self.job.to {
            Format::Png => self.png_at(img, scale, at_floor),
            _ => self.lossy_at(img.as_ref().unwrap_or(img8), scale, at_floor),
        }
    }

    fn best(&self) -> Option<&Cand> {
        self.found
            .iter()
            .max_by(|a, b| a.rank().partial_cmp(&b.rank()).expect("ölçek sayıdır"))
    }

    /// Bulunanlardan yazılacak olan: eşiği tutturan en büyük sonuç. O, ekranı doldurmuyorsa ya da hiç
    /// yoksa, daha büyük sonuçlarla birlikte ekran boyunda kaynağa benzerliğine bakılır. Renk
    /// kenarları çok olan ayrıntılı fotoğrafta (gökyüzü önünde yapraklar) eşiği yalnız en küçük boy
    /// tutturur: 24 MP'lik resim 480×320'ye iniyor, ekranda bulanık kalıyordu.
    fn pick(&mut self) -> Result<Option<Cand>, ConvertError> {
        let Some((good, scale)) = self.best().map(|b| (b.good, b.scale)) else {
            return Ok(None);
        };
        let area = f64::from(self.img8.width()) * f64::from(self.img8.height());
        let fills = scale >= 1.0 || area * scale * scale >= SCREEN_PX;
        let mut rivals = std::mem::take(&mut self.found);
        rivals.sort_by(|a, b| b.rank().partial_cmp(&a.rank()).expect("ölçek sayıdır"));
        // En iyi başta. Eşiği tutturanlardan yalnız o yarışır.
        rivals.dedup_by(|b, a| a.good && b.good);
        rivals.retain(|c| !good || c.scale >= scale);
        if (good && fills) || rivals.len() == 1 {
            return Ok(rivals.into_iter().next());
        }
        let k = (SCREEN_PX / area).sqrt().min(1.0);
        let (w, h) = scaled_size(self.img8.width(), self.img8.height(), k);
        let on_screen = |i: &DynamicImage| i.resize_exact(w, h, FilterType::Lanczos3);
        let source = on_screen(self.img8);
        let mut chosen: Option<(f64, Cand)> = None;
        for c in rivals {
            self.check()?;
            let bonus = if c.good { CLEAN_BONUS } else { 0.0 };
            let shown = on_screen(&codec::decode(&c.bytes, self.job.to)?);
            let s = score(&source, &shown) + bonus;
            if chosen.as_ref().is_none_or(|(b, _)| s > *b) {
                chosen = Some((s, c));
            }
        }
        Ok(chosen.map(|(_, c)| c))
    }

    fn fits(&self, n: usize) -> bool {
        n as u64 <= self.job.limit
    }

    fn out_of_time(&self) -> bool {
        Instant::now() >= self.job.deadline
    }

    fn remaining(&self) -> Duration {
        self.job.deadline.saturating_duration_since(Instant::now())
    }

    /// İlerleme: geçen sürenin bütçeye oranı (geri gitmez).
    fn tick(&self) {
        let total = self
            .job
            .deadline
            .saturating_duration_since(self.job.start)
            .as_secs_f32()
            .max(0.001);
        let p = 0.1 + 0.85 * (self.job.start.elapsed().as_secs_f32() / total).min(1.0);
        if p > self.shown.get() {
            self.shown.set(p);
            (self.job.ctl.progress)(p);
        }
    }

    fn check(&self) -> Result<(), ConvertError> {
        self.tick();
        self.job.ctl.check()
    }

    // --- PNG -----------------------------------------------------------------------------

    fn png_at(
        &mut self,
        scaled: Option<DynamicImage>,
        scale: f64,
        at_floor: bool,
    ) -> Result<Needed, ConvertError> {
        let full = scale >= 1.0;
        let job = self.job;
        // Ölçek 1'de kaynağın kendisi (16 bit olabilir), küçültülmüşte 8 bit.
        let img = match &scaled {
            Some(i) => i,
            None => &job.image,
        };
        let pixels = u64::from(img.width()) * u64::from(img.height());
        let png = Png::new(pixels);
        let limit = self.job.limit as f64;
        let sample = Sample::plan(img.width(), img.height(), SAMPLE_PX);
        let ratio = sample.ratio();
        let reference = sample.take(img);

        // 1. Kayıpsız. Resim örnek bütçesine sığıyorsa örnek resmin kendisidir.
        let whole = sample.is_whole();
        let first = png.lossless(&reference, self.remaining())?;
        let est = first.len() as f64 * ratio;
        self.check()?;
        let mut needed_true = est;
        if est <= limit * 1.15 {
            let bytes = if whole {
                first
            } else {
                png.lossless(img, self.remaining())?
            };
            self.check()?;
            needed_true = bytes.len() as f64;
            if self.fits(bytes.len()) {
                self.found.push(Cand {
                    bytes,
                    scale,
                    lossless: true,
                    good: true,
                });
                return Ok(None);
            }
        }

        // 16 bitlik kaynakta 8 bite inmek gözle görünmez; bunu da dene.
        let img8: &DynamicImage = match &scaled {
            Some(i) => i,
            None => self.img8,
        };
        let sixteen = full && img8.color() != img.color();
        let reference8 = if sixteen {
            sample.take(img8)
        } else {
            reference
        };
        if sixteen {
            let first = png.lossless(&reference8, self.remaining())?;
            let est = first.len() as f64 * ratio;
            needed_true = est;
            if est <= limit * 1.15 {
                let bytes = if whole {
                    first
                } else {
                    png.lossless(img8, self.remaining())?
                };
                self.check()?;
                needed_true = bytes.len() as f64;
                if self.fits(bytes.len()) {
                    self.found.push(Cand {
                        bytes,
                        scale,
                        lossless: false,
                        good: true,
                    });
                    return Ok(None);
                }
            }
        }
        if self.out_of_time() && !self.found.is_empty() {
            return Ok(Some(needed_true));
        }

        // 2. 256 renk. Gri resim 8 bitte zaten en çok 256 tondur: kayıpsız adım yeterli.
        if matches!(img8, DynamicImage::ImageLuma8(_)) {
            return Ok(Some(needed_true));
        }
        let q = codec::palette(&reference8)?;
        let first = png.indexed(&q, self.remaining())?;
        let est = first.len() as f64 * ratio;
        let sample_score = score(&reference8, &q.preview());
        self.check()?;
        let acceptable = sample_score >= MIN_SCORE;
        if !(acceptable || at_floor || self.out_of_time()) {
            return Ok(Some(needed_true));
        }
        let mut needed_pal = est;
        if est <= limit * 1.15 || at_floor {
            let (q, bytes) = if whole {
                (q, first)
            } else {
                let q = codec::palette(img8)?;
                self.check()?;
                let bytes = png.indexed(&q, self.remaining())?;
                (q, bytes)
            };
            self.check()?;
            needed_pal = bytes.len() as f64;
            if self.fits(bytes.len()) {
                let s = score(&reference8, &sample.take(&q.preview()));
                self.found.push(Cand {
                    bytes,
                    scale,
                    lossless: false,
                    good: s >= MIN_SCORE,
                });
                if s >= MIN_SCORE {
                    return Ok(None);
                }
            }
        }
        Ok(Some(if acceptable { needed_pal } else { needed_true }))
    }

    // --- JPEG, WebP, AVIF ----------------------------------------------------------------

    fn lossy_at(
        &mut self,
        img: &DynamicImage,
        scale: f64,
        at_floor: bool,
    ) -> Result<Needed, ConvertError> {
        let to = self.job.to;
        let pixels = u64::from(img.width()) * u64::from(img.height());
        let mut enc = Lossy::new(to, pixels);
        enc.exif = self.job.avif_exif;
        let budget = if to == Format::Avif {
            SAMPLE_PX_AVIF
        } else {
            SAMPLE_PX
        };
        let sample = Sample::plan(img.width(), img.height(), budget);
        let mut probe = Probe {
            enc,
            reference: sample.take(img),
            ratio: sample.ratio(),
            corr: 1.0,
            sizes: BTreeMap::new(),
            scores: BTreeMap::new(),
            kept: sample.is_whole().then(BTreeMap::new),
            ctl: self.job.ctl,
        };
        let limit = self.job.limit as f64;

        // 1. Örnekte sınıra sığan en yüksek kalite, 2. tam resimle doğrulama.
        let mut fit: Option<(u8, Vec<u8>)> = None;
        let mut hi = Q_MAX;
        for _ in 0..4 {
            let q = match probe.max_fitting(Q_MIN, hi, limit)? {
                Some(q) => q,
                // Örnek tahmini temkinlidir (gerçeğin %0–12 üstü); en düşük kalite sınırın az
                // üstünde görünüyorsa tam resimle yine de dene.
                None if hi == Q_MAX && probe.estimate(Q_MIN)? <= limit * 1.15 => Q_MIN,
                None => break,
            };
            self.check()?;
            let bytes = probe.full(img, q)?;
            self.check()?;
            probe.learn(q, bytes.len());
            if self.fits(bytes.len()) {
                fit = Some((q, bytes));
                break;
            }
            if q == Q_MIN {
                break;
            }
            hi = q - 1;
        }
        // Tahmin temkinli çıktıysa bir üst kaliteyi de dene.
        if let Some((q, _)) = &fit {
            let q = *q;
            if q < Q_MAX && !self.out_of_time() {
                if let Some(up) = probe.max_fitting(q + 1, Q_MAX, limit)? {
                    let bytes = probe.full(img, up)?;
                    self.check()?;
                    if self.fits(bytes.len()) {
                        fit = Some((up, bytes));
                    }
                }
            }
        }

        // 3. Algısal ölçü.
        let mut offset = 0.0;
        let mut from = Q_MIN;
        if let Some((q, bytes)) = fit {
            let decoded = codec::decode(&bytes, to)?;
            let s = score(&probe.reference, &sample.take(&decoded));
            drop(decoded);
            self.check()?;
            let good = s >= MIN_SCORE;
            self.found.push(Cand {
                bytes,
                scale,
                lossless: false,
                good,
            });
            if good || at_floor {
                return Ok(None);
            }
            // Örnekte ölçülen puanı tam resimdekine hizala.
            offset = s - probe.score(q)?;
            from = q;
        } else if at_floor {
            return Ok(None);
        }
        if self.out_of_time() {
            // Hızlı yol: en düşük kalitede sığacak ölçeği hedefle.
            return Ok(Some(probe.estimate(Q_MIN)?));
        }

        // 4. Eşiği tutturan en düşük kalite ve onun tahmini boyutu.
        let q_good = match probe.max_below(from, Q_MAX, MIN_SCORE - offset)? {
            Some(q) if q < Q_MAX => q + 1,
            Some(_) => Q_MAX,
            None => Q_MIN,
        };
        self.check()?;
        Ok(Some(probe.estimate(q_good)?))
    }
}

/// Örnekte bir kalite denemesi: (kalite, kodlanmış baytlar, puan).
type Trial = (u8, Vec<u8>, Option<f64>);

/// Örnek mozaik üzerinde kalite → boyut ve kalite → puan ilişkisi (önbellekli).
struct Probe<'a> {
    enc: Lossy<'a>,
    reference: DynamicImage,
    ratio: f64,
    /// Tam resimle ölçülen gerçek boyutun örnek tahminine oranı.
    corr: f64,
    sizes: BTreeMap<u8, usize>,
    scores: BTreeMap<u8, f64>,
    /// Örnek resmin tamamıysa kodlanmış sonuçlar saklanır; tam resim için yeniden
    /// kodlanmaz.
    kept: Option<BTreeMap<u8, Vec<u8>>>,
    ctl: &'a Control<'a>,
}

impl Probe<'_> {
    /// Verilen kalite değerlerini örnekte paralel kodlar (puanı da ölçer).
    fn eval(&mut self, qs: &[u8], with_score: bool) -> Result<(), ConvertError> {
        let todo: Vec<u8> = qs
            .iter()
            .copied()
            .filter(|q| !self.sizes.contains_key(q) || (with_score && !self.scores.contains_key(q)))
            .collect();
        let cancel = self.ctl.cancel;
        let enc = self.enc;
        let reference = &self.reference;
        let results: Vec<Result<Trial, ConvertError>> = todo
            .par_iter()
            .map(|&q| {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(ConvertError::Cancelled);
                }
                let bytes = enc.encode(reference, q)?;
                let s = if with_score {
                    let decoded = codec::decode(&bytes, enc.format)?;
                    Some(score(reference, &decoded))
                } else {
                    None
                };
                Ok((q, bytes, s))
            })
            .collect();
        for r in results {
            let (q, bytes, s) = r?;
            self.sizes.insert(q, bytes.len());
            if let Some(s) = s {
                self.scores.insert(q, s);
            }
            if let Some(kept) = &mut self.kept {
                kept.insert(q, bytes);
            }
        }
        Ok(())
    }

    /// Tam resmi `q` kalitesinde kodlar.
    fn full(&mut self, img: &DynamicImage, q: u8) -> Result<Vec<u8>, ConvertError> {
        if let Some(bytes) = self.kept.as_mut().and_then(|k| k.remove(&q)) {
            return Ok(bytes);
        }
        self.enc.encode(img, q)
    }

    fn estimate(&mut self, q: u8) -> Result<f64, ConvertError> {
        self.eval(&[q], false)?;
        Ok(self.sizes[&q] as f64 * self.ratio * self.corr)
    }

    fn score(&mut self, q: u8) -> Result<f64, ConvertError> {
        self.eval(&[q], true)?;
        Ok(self.scores[&q])
    }

    /// Tam resmin `q` kalitesindeki gerçek boyutuyla tahmini düzeltir.
    fn learn(&mut self, q: u8, full: usize) {
        if let Some(&n) = self.sizes.get(&q) {
            if n > 0 {
                self.corr = full as f64 / (n as f64 * self.ratio);
            }
        }
    }

    /// `[lo, hi]` içinde tahmini boyutu `limit`'e sığan en yüksek kalite.
    fn max_fitting(&mut self, lo: u8, hi: u8, limit: f64) -> Result<Option<u8>, ConvertError> {
        let fits = |p: &Self, q: u8| p.sizes[&q] as f64 * p.ratio * p.corr <= limit;
        self.max_where(lo, hi, false, fits)
    }

    /// `[lo, hi]` içinde örnek puanı `target`'ın altında kalan en yüksek kalite.
    fn max_below(&mut self, lo: u8, hi: u8, target: f64) -> Result<Option<u8>, ConvertError> {
        self.max_where(lo, hi, true, |p, q| p.scores[&q] < target)
    }

    /// Kaliteyle azalan bir koşulun (küçük kalitede doğru) doğru olduğu en yüksek kalite.
    /// Her turda aralığa eşit dağılmış `PARALLEL` değer birlikte denenir.
    fn max_where(
        &mut self,
        lo: u8,
        hi: u8,
        with_score: bool,
        pred: impl Fn(&Self, u8) -> bool,
    ) -> Result<Option<u8>, ConvertError> {
        if lo > hi {
            return Ok(None);
        }
        // `good` doğru olduğu bilinen en yüksek, `bad` yanlış olduğu bilinen en düşük değer.
        let mut good = i32::from(lo) - 1;
        let mut bad = i32::from(hi) + 1;
        while bad - good > 1 {
            let gap = bad - good;
            let n = (PARALLEL as i32).min(gap - 1);
            let mut qs: Vec<u8> = (1..=n).map(|i| (good + gap * i / (n + 1)) as u8).collect();
            qs.dedup();
            self.eval(&qs, with_score)?;
            for &q in &qs {
                let q = i32::from(q);
                if q <= good || q >= bad {
                    continue;
                }
                if pred(self, q as u8) {
                    good = q;
                } else {
                    bad = q;
                    break;
                }
            }
        }
        Ok((good >= i32::from(lo)).then_some(good as u8))
    }
}

/// 16 bitlik resmin 8 bitlik hâli; resim zaten 8 bitse `None`.
fn to_8bit(img: &DynamicImage) -> Option<DynamicImage> {
    use DynamicImage::*;
    Some(match img {
        ImageLuma8(_) | ImageLumaA8(_) | ImageRgb8(_) | ImageRgba8(_) => return None,
        ImageLuma16(_) => ImageLuma8(img.to_luma8()),
        ImageLumaA16(_) => ImageLumaA8(img.to_luma_alpha8()),
        _ if img.color().has_alpha() => ImageRgba8(img.to_rgba8()),
        _ => ImageRgb8(img.to_rgb8()),
    })
}

/// Ölçeklenmiş boyut; en kısa kenar `MIN_SIDE`'ın altına inmez (kaynak zaten küçük değilse).
fn scaled_size(w: u32, h: u32, scale: f64) -> (u32, u32) {
    let mut nw = (f64::from(w) * scale).round().max(1.0) as u32;
    let mut nh = (f64::from(h) * scale).round().max(1.0) as u32;
    let short = w.min(h);
    if short >= MIN_SIDE && nw.min(nh) < MIN_SIDE {
        let s = f64::from(MIN_SIDE) / f64::from(short);
        nw = (f64::from(w) * s).ceil() as u32;
        nh = (f64::from(h) * s).ceil() as u32;
    }
    (nw.min(w), nh.min(h))
}

/// Sonraki ölçek. Boyut ≈ k · pikselᵃ ilişkisinin `a` üssü son iki ölçekten öğrenilir
/// (fotoğrafta ~1, düz renkli çizimde daha küçük); tek ölçek varken 1 alınır.
fn next_scale(history: &[(f64, f64)], limit: f64, scale: f64, w: u32, h: u32) -> f64 {
    // Her adımda en az %8, en çok %80 küçült.
    target_scale(history, limit, w, h).clamp(scale * 0.2, scale * 0.92)
}

/// Son noktadan, öğrenilen üsle sınıra (payıyla) denk gelen ölçek.
fn target_scale(history: &[(f64, f64)], limit: f64, w: u32, h: u32) -> f64 {
    let &(px, needed) = history.last().expect("en az bir ölçek");
    let mut a = 1.0;
    if let [.., (p1, n1), (p2, n2)] = history {
        if p1 > p2 && n1 > n2 && *n2 > 0.0 {
            a = ((n1 / n2).ln() / (p1 / p2).ln()).clamp(0.4, 1.5);
        }
    }
    let target_px = px * (limit * AIM / needed.max(1.0)).powf(1.0 / a);
    (target_px / (f64::from(w) * f64::from(h))).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_size_respects_min_side() {
        assert_eq!(scaled_size(4000, 3000, 0.5), (2000, 1500));
        let (w, h) = scaled_size(4000, 3000, 0.01);
        assert_eq!(h, 320);
        assert!(w >= 426);
        // Kaynak zaten küçükse ona dokunulmaz.
        assert_eq!(scaled_size(200, 100, 1.0), (200, 100));
    }

    /// Yumuşak geçişler üstünde ince çizgiler.
    fn picture() -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(1200, 800, |x, y| {
            let (fx, fy) = (f64::from(x), f64::from(y));
            let wave = (fx / 37.0).sin() * (fy / 23.0).cos() * 60.0;
            let line = if (x + 2 * y) % 41 < 2 { -70.0 } else { 0.0 };
            let c = |base: f64| (base + wave + line).clamp(0.0, 255.0) as u8;
            image::Rgb([c(90.0 + fx / 12.0), c(130.0), c(200.0 - fy / 8.0)])
        }))
    }

    /// `(ölçek, kalite, eşiği tutturdu mu)` adaylarından seçilenin ölçeği.
    fn picked(cands: &[(f64, u8, bool)]) -> f64 {
        let image = picture();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let ctl = Control::new(&cancel, &|_| {});
        let start = Instant::now();
        let enc = Lossy::new(Format::Jpeg, 960_000);
        let found = cands.iter().map(|&(scale, q, good)| {
            let (w, h) = scaled_size(1200, 800, scale);
            let small = image.resize_exact(w, h, FilterType::Lanczos3);
            Cand {
                bytes: enc.encode(&small, q).unwrap(),
                scale,
                lossless: false,
                good,
            }
        });
        let found = found.collect();
        let job = Job {
            image: image.clone(),
            avif_exif: None,
            to: Format::Jpeg,
            limit: 1,
            deadline: start + Duration::from_secs(60),
            start,
            ctl: &ctl,
        };
        let mut s = Search {
            job: &job,
            img8: &image,
            found,
            shown: Cell::new(0.1),
        };
        s.pick().unwrap().unwrap().scale
    }

    #[test]
    fn among_rough_results_the_one_that_looks_best_on_screen_wins() {
        // En büyüğü bloklara bölünmüş; yarı boydaki ekranda daha iyi.
        assert_eq!(picked(&[(1.0, Q_MIN, false), (0.5, 75, false)]), 0.5);
        // Küçüğü eşiği tuttursa da ekranda bulanık kalıyor.
        assert_eq!(picked(&[(0.8, 80, false), (0.4, 95, true)]), 0.8);
        // Ekranda yakın görünüyorlarsa temiz olan seçilir.
        assert_eq!(picked(&[(0.8, 60, false), (0.78, 60, true)]), 0.78);
        // Bütün boyda eşiği tutturan sonuç her zaman kazanır.
        assert_eq!(picked(&[(0.5, 90, false), (1.0, 60, true)]), 1.0);
    }

    #[test]
    fn next_scale_shrinks_towards_the_limit() {
        // 4 kat büyük → piksel 1/4'e (ölçek ~0.5), pay ile biraz daha az.
        let s = next_scale(&[(1e7, 4e6)], 1e6, 1.0, 4000, 2500);
        assert!(s > 0.4 && s < 0.5, "{s}");
        // Neredeyse sığıyor → en az %8 küçült.
        let s = next_scale(&[(1e7, 1.01e6)], 1e6, 1.0, 4000, 2500);
        assert!((s - 0.92).abs() < 1e-9);
    }
}
