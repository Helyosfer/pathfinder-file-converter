//! Ekran kartı sırası (ana süreç). Donanımda aynı anda tek video kodlanır (`pf_convert::GpuSlot`).
//!
//! H.264 bileşeni olmayan ve GPU'ya uygun bir iş kartı dolu bulursa hata vermez: işçisi `gpuBusy`
//! ile hemen kapanır, iş burada sıraya girer. Sırada bekleyen işin süreci, geçici dosyası ve
//! işlemci izni yoktur; resim, ses, PDF ve GPU istemeyen işler onu beklemez.
//!
//! - Uygulama içinde sıra geliş sırasıyladır (tokio semaforu adildir); bekleyen varken gelen iş
//!   yuvaya bakmadan sıraya girer.
//! - Başka bir uygulama örneğinin tuttuğu yuvayı yalnızca sıranın başındaki iş bekler. Sahibi
//!   ilerlemeyi keserse bekleme `gpuBusy` ile biter.
//! - Sırası gelen iş, başlamadan önce ya ek izni (`GpuCache::extra`, bellek yetiyorsa) ya da yeniden
//!   bir işlemci iznini alır: etkin iş sayısı sınırı (en fazla sınır + 1) değişmez.
//! - Bileşen kuruluysa iş hiç buraya girmez; işçi kart doluyken CPU'da kodlar.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use pf_convert::{ConvertError, Gpu, GpuSlot, HwVideo, SlotError, WhenBusy};
use pf_core::Format;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::gpu::GpuCache;
use crate::jobs::{JobLimit, JobPermit};
use crate::worker::GpuEvent;

pub struct GpuQueue {
    limit: Arc<JobLimit>,
    gpus: Arc<GpuCache>,
    turn: Arc<Semaphore>,
    /// Donanım yuvası boşalana kadar bekler (testlerde değişir).
    slot_free: fn(&AtomicBool) -> Result<(), SlotError>,
}

/// Bir işin sabit bilgileri.
pub struct Request {
    pub hw: HwVideo,
    pub target: Format,
    pub jobs: u32,
    pub memory_mb: u64,
    pub cancel: Arc<AtomicBool>,
}

/// İşçinin tek çalıştırılışına verilecek ekran kartı bilgisi.
pub struct Attempt {
    pub gpu: Option<Gpu>,
    pub when_busy: WhenBusy,
}

impl GpuQueue {
    pub fn new(limit: Arc<JobLimit>, gpus: Arc<GpuCache>) -> Self {
        GpuQueue {
            limit,
            gpus,
            turn: Arc::new(Semaphore::new(1)),
            slot_free: |cancel| GpuSlot::wait(cancel, &|| {}).map(drop),
        }
    }

    /// `work`'ü (bir işçi süreci) çalıştırır; kart doluysa sıraya sokup yeniden çalıştırır.
    ///
    /// `waiting`, iş her beklemeye geçtiğinde çağrılır (yinelenebilir).
    pub async fn run<T, N, W>(
        &self,
        permit: JobPermit,
        req: Request,
        waiting: N,
        work: W,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        N: Fn() + Send + Sync + 'static,
        W: Fn(Attempt, &mut dyn FnMut(GpuEvent)) -> Result<T, String> + Send + Sync + 'static,
    {
        let shared = Arc::new((req, work));
        let mut hold = Hold {
            permit: Some(permit),
            extra: None,
            turn: None,
        };
        // Sırada bekleyen varken gelen iş onların önüne geçmesin.
        let mut when = if self.turn.available_permits() > 0 {
            WhenBusy::Report
        } else {
            WhenBusy::Defer
        };
        loop {
            let (r, probed);
            (r, probed, hold) = self.attempt(&shared, when, hold).await?;
            let busy = r.as_ref().is_err_and(|e| e == ConvertError::GpuBusy.code());
            // Sırası gelmiş ve kartı bilinen iş işçide beklemiştir: `gpuBusy` artık sondur.
            if !busy || (when == WhenBusy::Wait && probed) {
                return r;
            }
            waiting();
            hold.permit = None;
            hold.extra = None;
            let cancel = &shared.0.cancel;
            if hold.turn.is_none() {
                let turn = self.turn.clone().acquire_owned();
                hold.turn = unless_cancelled(cancel, turn).await?.ok();
            }
            let (free, flag) = (self.slot_free, cancel.clone());
            tokio::task::spawn_blocking(move || free(&flag))
                .await
                .map_err(|_| "internal".to_string())?
                .map_err(|e| ConvertError::from(e).code().to_string())?;
            hold.extra = self.gpus.extra(shared.0.jobs, shared.0.memory_mb);
            if hold.extra.is_none() {
                hold.permit = unless_cancelled(cancel, self.limit.acquire()).await?;
            }
            when = WhenBusy::Wait;
        }
    }

    /// İşçiyi bir kez çalıştırır. Dönen `bool`: kartın durumu biliniyordu.
    async fn attempt<T, W>(
        &self,
        shared: &Arc<(Request, W)>,
        when: WhenBusy,
        mut hold: Hold,
    ) -> Result<(Result<T, String>, bool, Hold), String>
    where
        T: Send + 'static,
        W: Fn(Attempt, &mut dyn FnMut(GpuEvent)) -> Result<T, String> + Send + Sync + 'static,
    {
        let (gpus, turn, shared) = (self.gpus.clone(), self.turn.clone(), shared.clone());
        tokio::task::spawn_blocking(move || {
            let (req, work) = &*shared;
            let card = gpus.for_job(req.hw, req.target);
            let probed = card.is_ok();
            let attempt = Attempt {
                // Kart şu anda sınanamıyor: GPU'ya uygun iş geri dönsün, ötekiler etkilenmesin.
                when_busy: if probed { when } else { WhenBusy::Defer },
                gpu: card.unwrap_or(None),
            };
            let r = work(attempt, &mut |event| {
                if event != GpuEvent::Started {
                    return;
                }
                if hold.turn.is_none() {
                    hold.turn = turn.clone().try_acquire_owned().ok();
                }
                // Kodlama GPU'da: bellek yetiyorsa işlemci izni sıradaki işe geçer. Ek izin iş
                // bitene kadar kalır (GPU hatasından sonra işlemciye dönülebilir).
                if hold.extra.is_none() {
                    hold.extra = gpus.extra(req.jobs, req.memory_mb);
                    if hold.extra.is_some() {
                        hold.permit = None;
                    }
                }
            });
            (r, probed, hold)
        })
        .await
        .map_err(|_| "internal".to_string())
    }
}

/// İşin tuttuğu izinler. Alanlar bu sırayla bırakılır: ek izin, sıradaki GPU işinden önce boşalır.
struct Hold {
    extra: Option<OwnedSemaphorePermit>,
    permit: Option<JobPermit>,
    /// Ekran kartı sırası.
    turn: Option<OwnedSemaphorePermit>,
}

/// `f`'i bekler; iptal edilirse en geç 100 ms içinde `cancelled` ile bırakır.
/// Sıra iptalden sonra gelmişse de iş başlamaz.
async fn unless_cancelled<F: Future>(cancel: &AtomicBool, f: F) -> Result<F::Output, String> {
    let mut f = std::pin::pin!(f);
    loop {
        let r = tokio::time::timeout(Duration::from_millis(100), &mut f).await;
        if cancel.load(Ordering::Relaxed) {
            return Err(ConvertError::Cancelled.code().into());
        }
        if let Ok(v) = r {
            return Ok(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_convert::GpuApi;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;
    use std::time::Instant;

    const PLENTY: u64 = 64 * 1024;

    fn card() -> Gpu {
        Gpu {
            api: GpuApi::Nvenc,
            device: None,
            name: "NVIDIA".into(),
        }
    }

    fn block_on<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(f)
    }

    /// Donanım yuvasının ve işçinin taklidi: motorun `WhenBusy` sözleşmesini uygular.
    #[derive(Default)]
    struct Card {
        busy: AtomicBool,
        active: AtomicUsize,
        overlap: AtomicBool,
        runs: AtomicUsize,
        order: Mutex<Vec<u32>>,
        waited: Mutex<Vec<u32>>,
        started: Mutex<Vec<u32>>,
        /// Bu iş donanımda gerçek hata verir.
        broken: Option<u32>,
    }

    impl Card {
        fn work(
            &self,
            id: u32,
            a: Attempt,
            event: &mut dyn FnMut(GpuEvent),
        ) -> Result<u32, String> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            if a.when_busy == WhenBusy::Defer {
                return Err("gpuBusy".into());
            }
            if a.gpu.is_none() {
                return Err("needsH264".into());
            }
            while self.busy.swap(true, Ordering::SeqCst) {
                if a.when_busy == WhenBusy::Report {
                    return Err("gpuBusy".into());
                }
                event(GpuEvent::Waiting);
                std::thread::sleep(Duration::from_millis(5));
            }
            event(GpuEvent::Started);
            self.started.lock().unwrap().push(id);
            if self.active.fetch_add(1, Ordering::SeqCst) > 0 {
                self.overlap.store(true, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(60));
            self.active.fetch_sub(1, Ordering::SeqCst);
            self.busy.store(false, Ordering::SeqCst);
            if self.broken == Some(id) {
                return Err("needsH264".into());
            }
            self.order.lock().unwrap().push(id);
            Ok(id)
        }
    }

    fn queue(limit: u32, probe: crate::gpu::Probe) -> Arc<GpuQueue> {
        Arc::new(GpuQueue {
            slot_free: |_| Ok(()),
            ..GpuQueue::new(JobLimit::new(limit), Arc::new(GpuCache::new(probe)))
        })
    }

    fn req(cancel: &Arc<AtomicBool>, memory_mb: u64) -> Request {
        Request {
            hw: HwVideo::On,
            target: Format::Mp4,
            jobs: 2,
            memory_mb,
            cancel: cancel.clone(),
        }
    }

    async fn job(
        q: Arc<GpuQueue>,
        c: Arc<Card>,
        id: u32,
        cancel: Arc<AtomicBool>,
        memory_mb: u64,
    ) -> Result<u32, String> {
        let permit = q.limit.acquire().await.unwrap();
        let told = c.clone();
        let waiting = move || told.waited.lock().unwrap().push(id);
        let work = move |a: Attempt, event: &mut dyn FnMut(GpuEvent)| c.work(id, a, event);
        q.run(permit, req(&cancel, memory_mb), waiting, work).await
    }

    async fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "beklenen olmadı: {what}");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    fn never() -> Arc<AtomicBool> {
        Arc::default()
    }

    #[test]
    fn busy_jobs_queue_in_order_and_all_finish() {
        let (q, c) = (queue(2, || Ok(Some(card()))), Arc::new(Card::default()));
        block_on(async {
            let mut jobs = Vec::new();
            for id in 1..=4 {
                jobs.push(tokio::spawn(job(q.clone(), c.clone(), id, never(), PLENTY)));
                // Geliş sırası belli olsun: bir önceki işin ilk denemesi başlasın.
                until("deneme", || c.runs.load(Ordering::SeqCst) >= id as usize).await;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            for (id, j) in (1..).zip(jobs) {
                assert_eq!(j.await.unwrap(), Ok(id));
            }
        });
        assert_eq!(*c.order.lock().unwrap(), [1, 2, 3, 4]);
        assert!(
            !c.overlap.load(Ordering::SeqCst),
            "donanımda iki iş çakıştı"
        );
        // Hemen başlayan iş beklemede görünmez; sıradakiler görünür.
        let waited = c.waited.lock().unwrap();
        assert!(!waited.contains(&1) && [2, 3, 4].iter().all(|i| waited.contains(i)));
        assert_eq!(q.turn.available_permits(), 1);
    }

    #[test]
    fn a_waiting_job_does_not_hold_a_cpu_permit() {
        // Sınır 1: iki video işi (biri GPU'da, biri sırada) resim işini durdurmaz.
        let (q, c) = (queue(1, || Ok(Some(card()))), Arc::new(Card::default()));
        c.busy.store(true, Ordering::SeqCst); // Kart meşgul (başka bir iş).
        block_on(async {
            let q2 = Arc::new(GpuQueue {
                slot_free: |cancel| {
                    while !cancel.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(SlotError::Cancelled)
                },
                ..GpuQueue::new(q.limit.clone(), q.gpus.clone())
            });
            let cancel = never();
            let video = tokio::spawn(job(q2, c.clone(), 1, cancel.clone(), PLENTY));
            until("video denendi", || c.runs.load(Ordering::SeqCst) == 1).await;
            let image = tokio::time::timeout(Duration::from_secs(2), q.limit.acquire()).await;
            assert!(image.is_ok(), "bekleyen video işi işlemci iznini tutuyor");
            assert!(!video.is_finished(), "iş beklemeden bitti");
            cancel.store(true, Ordering::Relaxed);
            assert_eq!(video.await.unwrap(), Err("cancelled".into()));
        });
        assert!(
            c.started.lock().unwrap().is_empty(),
            "başlamayan iş başladı göründü"
        );
    }

    #[test]
    fn cancelling_a_queued_job_lets_the_next_one_run() {
        let (q, c) = (queue(3, || Ok(Some(card()))), Arc::new(Card::default()));
        block_on(async {
            let stop = never();
            let one = tokio::spawn(job(q.clone(), c.clone(), 1, never(), PLENTY));
            until("ilk iş GPU'da", || c.started.lock().unwrap().len() == 1).await;
            let two = tokio::spawn(job(q.clone(), c.clone(), 2, stop.clone(), PLENTY));
            until("ikinci denendi", || c.runs.load(Ordering::SeqCst) == 2).await;
            let three = tokio::spawn(job(q.clone(), c.clone(), 3, never(), PLENTY));
            stop.store(true, Ordering::Relaxed);
            assert_eq!(two.await.unwrap(), Err("cancelled".into()));
            assert_eq!(one.await.unwrap(), Ok(1));
            assert_eq!(three.await.unwrap(), Ok(3));
        });
        assert_eq!(*c.started.lock().unwrap(), [1, 3]);
    }

    #[test]
    fn a_card_that_was_busy_at_first_launch_is_probed_again() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let q = queue(1, || match CALLS.fetch_add(1, Ordering::SeqCst) {
            0 => Err(SlotError::Busy),
            _ => Ok(Some(card())),
        });
        let c = Arc::new(Card::default());
        assert_eq!(block_on(job(q, c, 1, never(), PLENTY)), Ok(1));
        assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_unusable_lock_is_reported_as_such() {
        let q = Arc::new(GpuQueue {
            slot_free: |_| Err(SlotError::Unavailable),
            ..GpuQueue::new(
                JobLimit::new(1),
                Arc::new(GpuCache::new(|| Err(SlotError::Unavailable))),
            )
        });
        let r = block_on(job(q.clone(), Arc::default(), 1, never(), PLENTY));
        assert_eq!(r, Err("gpuLock".into()));
        assert_eq!(q.turn.available_permits(), 1);
    }

    #[test]
    fn missing_or_failing_hardware_still_asks_for_the_component() {
        let q = queue(2, || Ok(None));
        let r = block_on(job(q, Arc::default(), 1, never(), PLENTY));
        assert_eq!(r, Err("needsH264".into()));
        let c = Arc::new(Card {
            broken: Some(1),
            ..Card::default()
        });
        let q = queue(2, || Ok(Some(card())));
        assert_eq!(
            block_on(job(q.clone(), c.clone(), 1, never(), PLENTY)),
            Err("needsH264".into())
        );
        assert_eq!(c.started.lock().unwrap().len(), 1, "tek donanım denemesi");
        // Sıra bırakıldı: sonraki iş çalışır.
        assert_eq!(block_on(job(q, c, 2, never(), PLENTY)), Ok(2));
    }

    #[test]
    fn without_spare_memory_a_queued_job_needs_a_cpu_permit_again() {
        static FREE: AtomicBool = AtomicBool::new(false);
        let q = Arc::new(GpuQueue {
            slot_free: |_| {
                while !FREE.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Ok(())
            },
            ..GpuQueue::new(
                JobLimit::new(1),
                Arc::new(GpuCache::new(|| Ok(Some(card())))),
            )
        });
        let c = Arc::new(Card::default());
        block_on(async {
            c.busy.store(true, Ordering::SeqCst);
            let video = tokio::spawn(job(q.clone(), c.clone(), 1, never(), 0));
            until("video sırada", || c.waited.lock().unwrap().len() == 1).await;
            // Video beklerken resim işi izni aldı; yuva sonra boşaldı.
            let image = q.limit.acquire().await.unwrap();
            FREE.store(true, Ordering::SeqCst);
            c.busy.store(false, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(150)).await;
            let running = c.active.load(Ordering::SeqCst);
            let started = c.started.lock().unwrap().len();
            assert_eq!((running, started), (0, 0), "sınırın üstünde iş başladı");
            drop(image);
            assert_eq!(video.await.unwrap(), Ok(1));
        });
    }
}
