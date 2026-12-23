//! Video için ekran kartı: sınama sonucu ana süreçte bir kez alınır ve uygulama açık kaldıkça
//! saklanır. Sınamanın kendisi (0,1–0,2 sn'lik gerçek kodlama denemesi) işçi süreçte çalışır
//! (`gpu_probe`); burası yalnızca sonucu saklar, arayüze gösterir ve dönüşümlere geçirir.
//!
//! Sınama ilk kez ya Ayarlar açılınca (`gpu_status`) ya da ilk video dönüşümünde yapılır;
//! dönüşüm yolunda yalnızca açık/otomatik ayarında H.264 hedefleri için yapılır.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use pf_convert::{Gpu, GpuApi, HwVideo, SlotError};
use pf_core::Format;
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::scan::SLOW_BENCH_MS;

/// `gpu_status` komutunun yanıtı: `{ available, busy?, name?, api? }` (`api`: `nvenc`, `vaapi`,
/// `vulkan`). `busy`: kart şu anda başka bir işte olduğundan sınanamadı; sonuç saklanmadı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GpuStatus {
    pub available: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api: Option<GpuApi>,
}

impl GpuStatus {
    /// Kart yok, sınama başarısız ya da sınanamadı: arayüz "işlemci kullanılıyor" der.
    pub fn unavailable() -> Self {
        GpuStatus {
            available: false,
            busy: false,
            name: None,
            api: None,
        }
    }

    fn of(gpu: Option<&Gpu>) -> Self {
        let Some(g) = gpu else {
            return Self::unavailable();
        };
        let name = Some(g.name.trim().to_owned()).filter(|n| !n.is_empty());
        GpuStatus {
            available: true,
            busy: false,
            name,
            api: Some(g.api),
        }
    }
}

/// Sınama: `Ok(None)` kart yok, `Err` şu anda bilinemiyor (yuva dolu ya da kilit açılamıyor).
pub type Probe = fn() -> Result<Option<Gpu>, SlotError>;

/// Sınama sonucunun saklandığı yer (`AppState`'te tek tane).
pub struct GpuCache {
    probe: Probe,
    found: Mutex<Option<Option<Gpu>>>,
    extra: Arc<Semaphore>,
}

impl GpuCache {
    pub fn new(probe: Probe) -> Self {
        GpuCache {
            probe,
            found: Mutex::new(None),
            extra: Arc::new(Semaphore::new(1)),
        }
    }

    /// İlk çağrıda sınar (sürene kadar bekletir; aynı anda gelen çağrılar aynı sonucu bekler),
    /// sonra saklanan sonucu döner. Sınama paniklerse kart yok sayılır. Kartın durumu
    /// bilinemediyse (`Err`) hiçbir şey saklanmaz: sonraki çağrı yeniden sınar.
    pub fn get(&self) -> Result<Option<Gpu>, SlotError> {
        let mut found = crate::lock(&self.found);
        if let Some(gpu) = &*found {
            return Ok(gpu.clone());
        }
        let gpu = catch_unwind(AssertUnwindSafe(self.probe)).unwrap_or(Ok(None))?;
        *found = Some(gpu.clone());
        Ok(gpu)
    }

    pub fn status(&self) -> GpuStatus {
        match self.get() {
            Ok(gpu) => GpuStatus::of(gpu.as_ref()),
            Err(e) => GpuStatus {
                busy: e == SlotError::Busy,
                ..GpuStatus::unavailable()
            },
        }
    }

    /// Her işçi için 1,5 GiB ve sistem için 2 GiB pay yoksa ek işçi açma.
    /// GPU hatasıyla işlemciye dönülse bile etkin iş sayısı en fazla sınır + 1 olur.
    pub fn extra(&self, jobs: u32, memory_mb: u64) -> Option<OwnedSemaphorePermit> {
        if memory_mb < 2048 + (u64::from(jobs) + 1) * 1536 {
            return None;
        }
        self.extra.clone().try_acquire_owned().ok()
    }

    /// Bir dönüşüme geçirilecek kart. Ayar kapalıysa ya da hedef bir video biçimi değilse
    /// (resim, ses, GIF; ekran kartı yalnızca H.264 kodlayan video işlerinde işe yarar) sınama
    /// yapılmaz ve `None` döner. Asıl karar (H.264 mü, kopya mı, içerik ağır mı) motorundur.
    pub fn for_job(&self, hw: HwVideo, target: Format) -> Result<Option<Gpu>, SlotError> {
        if hw == HwVideo::Off || !matches!(target, Format::Mp4 | Format::Mkv | Format::Mov) {
            return Ok(None);
        }
        self.get()
    }
}

/// Ayar dosyasındaki değer → motorun değeri.
pub fn hw_video(h: pf_store::HwVideo, bench_ms: Option<u64>) -> HwVideo {
    match h {
        pf_store::HwVideo::Auto if bench_ms.is_some_and(|ms| ms > SLOW_BENCH_MS) => HwVideo::On,
        pf_store::HwVideo::Auto => HwVideo::Auto,
        pf_store::HwVideo::On => HwVideo::On,
        pf_store::HwVideo::Off => HwVideo::Off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn radeon() -> Gpu {
        Gpu {
            api: GpuApi::Vaapi,
            device: Some("/dev/dri/renderD128".into()),
            name: "AMD Radeon Graphics".into(),
        }
    }

    #[test]
    fn probes_once_and_keeps_the_result() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Result<Option<Gpu>, SlotError> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Ok(Some(radeon()))
        }
        let c = GpuCache::new(probe);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0, "oluştururken sınanmaz");
        assert!(c.status().available);
        assert_eq!(c.get(), Ok(Some(radeon())));
        assert_eq!(c.for_job(HwVideo::Auto, Format::Mp4), Ok(Some(radeon())));
        assert!(c.status().available);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn concurrent_first_calls_probe_once() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Result<Option<Gpu>, SlotError> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(50));
            Ok(Some(radeon()))
        }
        let c = GpuCache::new(probe);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| assert!(c.status().available));
            }
        });
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn status_json_matches_the_contract() {
        let found = serde_json::to_value(GpuStatus::of(Some(&radeon()))).unwrap();
        assert_eq!(
            found,
            serde_json::json!({"available": true, "name": "AMD Radeon Graphics", "api": "vaapi"})
        );
        for (api, name) in [
            (GpuApi::Nvenc, "nvenc"),
            (GpuApi::Vaapi, "vaapi"),
            (GpuApi::Vulkan, "vulkan"),
        ] {
            let g = Gpu { api, ..radeon() };
            assert_eq!(
                serde_json::to_value(GpuStatus::of(Some(&g))).unwrap()["api"],
                name
            );
        }
        let none = serde_json::to_value(GpuStatus::of(None)).unwrap();
        assert_eq!(none, serde_json::json!({"available": false}));
        assert_eq!(GpuStatus::of(None), GpuStatus::unavailable());
        // Adı boş gelen kartta ad gösterilmez, API gösterilir.
        let blank = Gpu {
            name: "  ".into(),
            ..radeon()
        };
        let v = serde_json::to_value(GpuStatus::of(Some(&blank))).unwrap();
        assert_eq!(v, serde_json::json!({"available": true, "api": "vaapi"}));
    }

    #[test]
    fn missing_card_is_unavailable() {
        let c = GpuCache::new(|| Ok(None));
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert_eq!(c.for_job(HwVideo::On, Format::Mp4), Ok(None));
    }

    #[test]
    fn panicking_probe_counts_as_no_card_and_is_not_retried() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Result<Option<Gpu>, SlotError> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            panic!("sınama çöktü (test)");
        }
        let c = GpuCache::new(probe);
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert_eq!(c.for_job(HwVideo::On, Format::Mkv), Ok(None));
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_busy_card_is_not_remembered_as_missing() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Result<Option<Gpu>, SlotError> {
            match CALLS.fetch_add(1, Ordering::SeqCst) {
                0 | 1 => Err(SlotError::Busy),
                2 => Err(SlotError::Unavailable),
                _ => Ok(Some(radeon())),
            }
        }
        let c = GpuCache::new(probe);
        assert_eq!(
            serde_json::to_value(c.status()).unwrap(),
            serde_json::json!({"available": false, "busy": true})
        );
        assert_eq!(c.for_job(HwVideo::On, Format::Mp4), Err(SlotError::Busy));
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert!(c.status().available);
        assert_eq!(c.get(), Ok(Some(radeon())));
        assert_eq!(CALLS.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn jobs_get_the_card_only_for_video_targets_and_when_not_off() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Result<Option<Gpu>, SlotError> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Ok(Some(radeon()))
        }
        let c = GpuCache::new(probe);
        // Kapalı ya da video olmayan hedef: sınama hiç yapılmaz.
        assert_eq!(c.for_job(HwVideo::Off, Format::Mp4), Ok(None));
        for t in [
            Format::Png,
            Format::Gif,
            Format::Mp3,
            Format::M4a,
            Format::Pdf,
            Format::Webm,
            Format::Avi,
        ] {
            assert_eq!(c.for_job(HwVideo::On, t), Ok(None), "{t:?}");
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);
        // Video hedeflerinde kart geçer; hangisinin gerçekten GPU'da kodlanacağına motor karar verir.
        for t in [Format::Mp4, Format::Mov, Format::Mkv] {
            assert_eq!(c.for_job(HwVideo::Auto, t), Ok(Some(radeon())), "{t:?}");
            assert_eq!(c.for_job(HwVideo::On, t), Ok(Some(radeon())), "{t:?}");
            assert_eq!(c.for_job(HwVideo::Off, t), Ok(None), "{t:?}");
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn extra_slot_is_unique_and_requires_memory() {
        let c = GpuCache::new(|| Ok(Some(radeon())));
        assert!(c.extra(2, 0).is_none());
        assert!(c.extra(2, 6655).is_none());
        let slot = c.extra(2, 6656).unwrap();
        assert!(c.extra(2, 16384).is_none());
        drop(slot);
        assert!(c.extra(2, 16384).is_some());
    }

    #[test]
    fn slow_cpu_overrides_only_auto_after_a_scan() {
        use pf_store::HwVideo as Pref;
        let slow = Some(SLOW_BENCH_MS + 1);
        assert_eq!(hw_video(Pref::Auto, None), HwVideo::Auto);
        assert_eq!(hw_video(Pref::Auto, Some(SLOW_BENCH_MS)), HwVideo::Auto);
        assert_eq!(hw_video(Pref::Auto, slow), HwVideo::On);
        assert_eq!(hw_video(Pref::On, None), HwVideo::On);
        assert_eq!(hw_video(Pref::Off, slow), HwVideo::Off);
    }
}
