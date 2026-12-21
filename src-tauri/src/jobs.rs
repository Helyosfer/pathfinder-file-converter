//! Aynı anda çalışan iş sayısı sınırı. Ayarlardan değiştirildiğinde hemen uygulanır; o anda
//! çalışan işler kesilmez.
//!
//! Sınır büyürken semafora izin eklenir. Küçülürken boştaki izinler hemen alınıp yok edilir;
//! yetmeyen kısım "borç" olarak tutulur ve biten işlerin izinleri semafora geri dönmek yerine
//! borçtan düşülür. Böylece (semafordaki toplam izin − borç) her an sınıra eşittir.

use std::sync::{Arc, Mutex};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub struct JobLimit {
    sem: Arc<Semaphore>,
    state: Mutex<State>,
}

struct State {
    limit: u32,
    /// Çalışan işler bitince geri verilmeyecek izin sayısı.
    debt: u32,
}

/// Bir işin çalışma izni; bırakılınca sıradaki işe geçer (ya da sınır küçüldüyse yok olur).
pub struct JobPermit {
    permit: Option<OwnedSemaphorePermit>,
    owner: Arc<JobLimit>,
}

impl JobLimit {
    pub fn new(limit: u32) -> Arc<Self> {
        let limit = limit.max(1);
        Arc::new(JobLimit {
            sem: Arc::new(Semaphore::new(limit as usize)),
            state: Mutex::new(State { limit, debt: 0 }),
        })
    }

    #[cfg(test)]
    pub fn limit(&self) -> u32 {
        crate::lock(&self.state).limit
    }

    /// Sınırı değiştirir (en az 1).
    pub fn set(&self, limit: u32) {
        let limit = limit.max(1);
        let mut st = crate::lock(&self.state);
        if limit > st.limit {
            let more = limit - st.limit;
            let paid = more.min(st.debt);
            st.debt -= paid;
            self.sem.add_permits((more - paid) as usize);
        } else {
            let mut cut = st.limit - limit;
            while cut > 0 {
                match self.sem.try_acquire() {
                    Ok(p) => {
                        p.forget();
                        cut -= 1;
                    }
                    Err(_) => break,
                }
            }
            st.debt += cut;
        }
        st.limit = limit;
    }

    /// Sıra gelene kadar bekler. Semafor kapatılmadığı için `None` yalnızca kuramsal.
    pub async fn acquire(self: &Arc<Self>) -> Option<JobPermit> {
        let permit = self.sem.clone().acquire_owned().await.ok()?;
        Some(JobPermit {
            permit: Some(permit),
            owner: self.clone(),
        })
    }

    #[cfg(test)]
    fn available(&self) -> usize {
        self.sem.available_permits()
    }
}

impl Drop for JobPermit {
    fn drop(&mut self) {
        let mut st = crate::lock(&self.owner.state);
        if st.debt > 0 {
            st.debt -= 1;
            if let Some(p) = self.permit.take() {
                p.forget();
            }
        }
        // Borç yoksa izin, alan bırakılınca olağan yoldan semafora döner.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn shrinking_waits_for_running_jobs() {
        let l = JobLimit::new(3);
        let (a, b) = block_on(async { (l.acquire().await.unwrap(), l.acquire().await.unwrap()) });
        assert_eq!(l.available(), 1);
        l.set(1);
        assert_eq!(l.limit(), 1);
        // Boştaki izin hemen gitti; çalışan iki iş sürüyor.
        assert_eq!(l.available(), 0);
        drop(a);
        // Biri bitti ama hâlâ bir iş çalışıyor: yeni iş başlayamaz.
        assert_eq!(l.available(), 0);
        drop(b);
        assert_eq!(l.available(), 1);
    }

    #[test]
    fn growing_pays_debt_first() {
        let l = JobLimit::new(2);
        let (a, b) = block_on(async { (l.acquire().await.unwrap(), l.acquire().await.unwrap()) });
        l.set(1);
        assert_eq!(l.available(), 0);
        l.set(3);
        // Borç (1) silindi, bir izin eklendi: 2 iş çalışırken 1 yer boş.
        assert_eq!(l.available(), 1);
        drop(a);
        drop(b);
        assert_eq!(l.available(), 3);
    }

    #[test]
    fn idle_limit_changes_apply_at_once() {
        let l = JobLimit::new(4);
        l.set(2);
        assert_eq!(l.available(), 2);
        l.set(0);
        assert_eq!((l.limit(), l.available()), (1, 1));
        l.set(8);
        assert_eq!(l.available(), 8);
    }

    #[test]
    fn waiting_job_starts_when_limit_grows() {
        let l = JobLimit::new(1);
        block_on(async {
            let a = l.acquire().await.unwrap();
            let waiting = tokio::spawn({
                let l = l.clone();
                async move { l.acquire().await.map(|_| ()) }
            });
            tokio::task::yield_now().await;
            assert!(!waiting.is_finished());
            l.set(2);
            assert!(waiting.await.unwrap().is_some());
            drop(a);
        });
        assert_eq!(l.available(), 2);
    }
}
