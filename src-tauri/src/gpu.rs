//! Video için ekran kartı: sınama sonucu ana süreçte bir kez alınır ve uygulama açık kaldıkça
//! saklanır. Sınamanın kendisi (0,1–0,2 sn'lik gerçek kodlama denemesi) işçi süreçte çalışır
//! (`gpu_probe`); burası yalnızca sonucu saklar, arayüze gösterir ve dönüşümlere geçirir.
//!
//! Sınama ilk kez ya Ayarlar açılınca (`gpu_status`) ya da ilk video dönüşümünde yapılır;
//! dönüşüm yolunda yalnızca açık/otomatik ayarında H.264 hedefleri için yapılır.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use pf_convert::{Gpu, GpuApi, HwVideo};
use pf_core::Format;
use serde::Serialize;
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::scan::SLOW_BENCH_MS;

/// `gpu_status` komutunun yanıtı: `{ available, name?, api? }` (`api`: `nvenc`, `vaapi`, `vulkan`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GpuStatus {
    pub available: bool,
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
            name,
            api: Some(g.api),
        }
    }
}

/// Sınama sonucunun saklandığı yer (`AppState`'te tek tane).
pub struct GpuCache {
    probe: fn() -> Option<Gpu>,
    found: OnceLock<Option<Gpu>>,
    extra: Semaphore,
}

impl GpuCache {
    pub fn new(probe: fn() -> Option<Gpu>) -> Self {
        GpuCache {
            probe,
            found: OnceLock::new(),
            extra: Semaphore::new(1),
        }
    }

    /// İlk çağrıda sınar (sürene kadar bekletir; aynı anda gelen çağrılar aynı sonucu bekler),
    /// sonra saklanan sonucu döner. Sınama paniklerse kart yok sayılır.
    pub fn get(&self) -> Option<&Gpu> {
        self.found
            .get_or_init(|| catch_unwind(AssertUnwindSafe(self.probe)).ok().flatten())
            .as_ref()
    }

    pub fn status(&self) -> GpuStatus {
        GpuStatus::of(self.get())
    }

    /// Her işçi için 1,5 GiB ve sistem için 2 GiB pay yoksa ek işçi açma.
    /// GPU hatasıyla işlemciye dönülse bile etkin iş sayısı en fazla sınır + 1 olur.
    pub fn extra(&self, jobs: u32, memory_mb: u64) -> Option<SemaphorePermit<'_>> {
        if memory_mb < 2048 + (u64::from(jobs) + 1) * 1536 {
            return None;
        }
        self.extra.try_acquire().ok()
    }

    /// Bir dönüşüme geçirilecek kart. Ayar kapalıysa ya da hedef bir video biçimi değilse
    /// (resim, ses, GIF; ekran kartı yalnızca H.264 kodlayan video işlerinde işe yarar) sınama
    /// yapılmaz ve `None` döner. Asıl karar (H.264 mü, kopya mı, içerik ağır mı) motorundur.
    pub fn for_job(&self, hw: HwVideo, target: Format) -> Option<&Gpu> {
        if hw == HwVideo::Off || !matches!(target, Format::Mp4 | Format::Mkv | Format::Mov) {
            return None;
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
        fn probe() -> Option<Gpu> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Some(radeon())
        }
        let c = GpuCache::new(probe);
        assert_eq!(CALLS.load(Ordering::SeqCst), 0, "oluştururken sınanmaz");
        assert!(c.status().available);
        assert_eq!(c.get(), Some(&radeon()));
        assert!(c.for_job(HwVideo::Auto, Format::Mp4).is_some());
        assert!(c.status().available);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn concurrent_first_calls_probe_once() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Option<Gpu> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(50));
            Some(radeon())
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
        let c = GpuCache::new(|| None);
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert!(c.for_job(HwVideo::On, Format::Mp4).is_none());
    }

    #[test]
    fn panicking_probe_counts_as_no_card_and_is_not_retried() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Option<Gpu> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            panic!("sınama çöktü (test)");
        }
        let c = GpuCache::new(probe);
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert_eq!(c.status(), GpuStatus::unavailable());
        assert!(c.for_job(HwVideo::On, Format::Mkv).is_none());
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn jobs_get_the_card_only_for_video_targets_and_when_not_off() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn probe() -> Option<Gpu> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            Some(radeon())
        }
        let c = GpuCache::new(probe);
        // Kapalı ya da video olmayan hedef: sınama hiç yapılmaz.
        assert!(c.for_job(HwVideo::Off, Format::Mp4).is_none());
        for t in [
            Format::Png,
            Format::Gif,
            Format::Mp3,
            Format::M4a,
            Format::Pdf,
            Format::Webm,
            Format::Avi,
        ] {
            assert!(c.for_job(HwVideo::On, t).is_none(), "{t:?}");
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 0);
        // Video hedeflerinde kart geçer; hangisinin gerçekten GPU'da kodlanacağına motor karar verir.
        for t in [Format::Mp4, Format::Mov, Format::Mkv] {
            assert_eq!(c.for_job(HwVideo::Auto, t), Some(&radeon()), "{t:?}");
            assert_eq!(c.for_job(HwVideo::On, t), Some(&radeon()), "{t:?}");
            assert!(c.for_job(HwVideo::Off, t).is_none(), "{t:?}");
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn extra_slot_is_unique_and_requires_memory() {
        let c = GpuCache::new(|| Some(radeon()));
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
