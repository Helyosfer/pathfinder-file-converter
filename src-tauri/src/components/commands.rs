//! OpenH264 bileşeninin Tauri komutları. Hata durumunda arayüzün çevirdiği kısa kod döner
//! (`ErrorCode::as_str`).
//!
//! Hiçbir komut kendiliğinden ağa çıkmaz: yalnızca `openh264_download` alt süreci başlatır ve
//! arayüz onu ancak kullanıcı "Cisco'dan indir" deyip onayladıktan sonra çağırır.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use pf_store::Settings;
use tauri::ipc::Channel;
use tauri::State;

use super::child;
use super::openh264::{
    self, component_dir, inspect, ErrorCode, Manifest, OnDisk, Status, UseCounter, OFFICIAL,
};
use crate::{lock, AppState};

/// Uygulama süreci içindeki bileşen durumu.
#[derive(Debug, Default)]
pub struct Openh264Runtime {
    /// Süren indirmenin iptal bayrağı; indirme yoksa `None`.
    running: Mutex<Option<Arc<AtomicBool>>>,
    /// Bu oturumdaki son indirme hatası.
    last_error: Mutex<Option<ErrorCode>>,
    /// Bileşeni kullanan dönüşümler. Dönüşüm tarafı `uses.acquire()` ile sayar; kaldırma, sayaç
    /// sıfır değilse reddedilir.
    pub uses: Arc<UseCounter>,
}

impl Openh264Runtime {
    /// İndirmeyi başlatır; bu süreçte zaten bir indirme sürüyorsa `None`.
    fn begin(&self) -> Option<Arc<AtomicBool>> {
        let mut r = lock(&self.running);
        if r.is_some() {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        *r = Some(flag.clone());
        Some(flag)
    }

    fn end(&self, result: Option<ErrorCode>) {
        *lock(&self.last_error) = result;
        *lock(&self.running) = None;
    }

    fn cancel(&self) {
        if let Some(f) = lock(&self.running).as_ref() {
            f.store(true, Ordering::Relaxed);
        }
    }

    fn downloading(&self) -> bool {
        lock(&self.running).is_some()
    }

    fn last_error(&self) -> Option<ErrorCode> {
        *lock(&self.last_error)
    }
}

fn current_status(
    rt: &Openh264Runtime,
    store: &Mutex<Settings>,
    data_dir: Option<&Path>,
) -> Status {
    let enabled = lock(store).openh264_enabled;
    if !openh264::supported() {
        let mut s = openh264::status(None, &OFFICIAL, enabled, false, rt.last_error());
        s.state = openh264::State::Unsupported;
        return s;
    }
    openh264::status(
        data_dir,
        &OFFICIAL,
        enabled,
        rt.downloading(),
        rt.last_error(),
    )
}

/// Ayarlardaki anahtarı değiştirip kaydeder. Açmak için bileşen kurulu ve sağlam olmalı.
/// Kayıt başarısızsa hiçbir şey değişmez.
pub(crate) fn set_enabled_in(
    store: &Mutex<Settings>,
    data_dir: Option<&Path>,
    m: &Manifest,
    enabled: bool,
) -> Result<(), ErrorCode> {
    if enabled {
        let installed = data_dir
            .map(|d| inspect(&component_dir(d), m))
            .is_some_and(|s| matches!(s, OnDisk::Installed(_)));
        if !installed {
            return Err(ErrorCode::NotInstalled);
        }
    }
    let mut cur = lock(store);
    let mut new = cur.clone();
    new.openh264_enabled = enabled;
    if let Some(d) = data_dir {
        new.save(d).map_err(|e| openh264::io_code(&e))?;
    }
    *cur = new;
    Ok(())
}

/// Kaldırır ve anahtarı kapatır.
pub(crate) fn remove_in(
    store: &Mutex<Settings>,
    data_dir: Option<&Path>,
    m: &Manifest,
    uses: &UseCounter,
) -> Result<(), ErrorCode> {
    let Some(d) = data_dir else { return Ok(()) };
    openh264::remove(&component_dir(d), m, uses)?;
    set_enabled_in(store, data_dir, m, false)
}

/// Bileşenin durumu. Kurulu dosyanın hash'i her çağrıda yeniden denetlenir (bozuk dosya
/// `broken` görünür, kendiliğinden yeniden indirilmez). Ağa çıkmaz.
#[tauri::command]
pub(crate) async fn openh264_status(state: State<'_, AppState>) -> Result<Status, ()> {
    let (rt, store, dir) = (
        state.openh264.clone(),
        state.settings.clone(),
        state.data_dir.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || current_status(&rt, &store, dir.as_deref()))
        .await
        .map_err(|_| ())
}

/// Cisco'dan indirir, doğrular ve kurar (ayrı süreçte). Yalnızca kullanıcı onayından sonra
/// çağrılır. Başarıda bileşen açılır (kullanıcı onu kullanmak için indirdi). İlerleme 0–1.
/// Kodlar: `network`, `tls`, `timeout`, `tooLarge`, `hashMismatch`, `busy`, `cancelled`,
/// `write`, `diskFull`, `unsupported`, `internal`.
#[tauri::command]
pub(crate) async fn openh264_download(
    state: State<'_, AppState>,
    on_progress: Channel<f32>,
) -> Result<Status, String> {
    if !openh264::supported() {
        return Err(ErrorCode::Unsupported.as_str().into());
    }
    let dir = state
        .data_dir
        .clone()
        .ok_or_else(|| ErrorCode::Write.as_str().to_string())?;
    let rt = state.openh264.clone();
    let cancel = rt
        .begin()
        .ok_or_else(|| ErrorCode::Busy.as_str().to_string())?;
    let store = state.settings.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let last = Mutex::new(-1.0f32);
        let progress = |p: f32| {
            let mut l = lock(&last);
            if p >= 1.0 || p - *l >= 0.01 {
                *l = p;
                let _ = on_progress.send(p);
            }
        };
        let r = child::download(&component_dir(&dir), &cancel, &progress)
            .and_then(|_| set_enabled_in(&store, Some(&dir), &OFFICIAL, true));
        rt.end(r.err());
        r.map(|()| current_status(&rt, &store, Some(&dir)))
            .map_err(|e| e.as_str().to_string())
    })
    .await
    .map_err(|_| ErrorCode::Internal.as_str().to_string())?
}

/// Süren indirmeyi iptal eder (alt süreç öldürülür, yarım dosya kalmaz).
#[tauri::command]
pub(crate) fn openh264_cancel(state: State<'_, AppState>) {
    state.openh264.cancel();
}

/// Bileşeni açar ya da kapatır. Açmak için kurulu ve sağlam olmalı (`notInstalled`).
#[tauri::command]
pub(crate) async fn openh264_set_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<Status, String> {
    let (rt, store, dir) = (
        state.openh264.clone(),
        state.settings.clone(),
        state.data_dir.clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        set_enabled_in(&store, dir.as_deref(), &OFFICIAL, enabled)
            .map(|()| current_status(&rt, &store, dir.as_deref()))
            .map_err(|e| e.as_str().to_string())
    })
    .await
    .map_err(|_| ErrorCode::Internal.as_str().to_string())?
}

/// Bileşeni kaldırır ve kapatır. Kodlar: `inUse` (dönüşüm sürüyor), `busy` (indirme sürüyor),
/// `unsafePath`, `write`.
#[tauri::command]
pub(crate) async fn openh264_remove(state: State<'_, AppState>) -> Result<Status, String> {
    let (rt, store, dir) = (
        state.openh264.clone(),
        state.settings.clone(),
        state.data_dir.clone(),
    );
    if rt.downloading() {
        return Err(ErrorCode::Busy.as_str().into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        remove_in(&store, dir.as_deref(), &OFFICIAL, &rt.uses)
            .map(|()| current_status(&rt, &store, dir.as_deref()))
            .map_err(|e| e.as_str().to_string())
    })
    .await
    .map_err(|_| ErrorCode::Internal.as_str().to_string())?
}

/// Cisco'nun BINARY_LICENSE metninin tamamı (derleme anında gömülü).
#[tauri::command]
pub(crate) fn openh264_license() -> &'static str {
    openh264::LICENSE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::openh264::tests::{bz2, fake_so, manifest_for, FakeFetch};
    use crate::components::openh264::{install, State as St};

    fn install_test(data: &Path, seed: u8) -> Manifest {
        let so = fake_so(seed);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        install(
            &component_dir(data),
            &m,
            &FakeFetch::new(c),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        m
    }

    #[test]
    fn enabling_needs_an_installed_component_and_is_persisted() {
        let t = tempfile::tempdir().unwrap();
        let store = Mutex::new(Settings::default());
        let so = fake_so(50);
        let m = manifest_for(&so, &bz2(&so));
        assert_eq!(
            set_enabled_in(&store, Some(t.path()), &m, true),
            Err(ErrorCode::NotInstalled)
        );
        assert!(!lock(&store).openh264_enabled);
        // Kapatmak her zaman olur.
        set_enabled_in(&store, Some(t.path()), &m, false).unwrap();

        let m = install_test(t.path(), 51);
        set_enabled_in(&store, Some(t.path()), &m, true).unwrap();
        assert!(lock(&store).openh264_enabled);
        assert!(
            Settings::load(t.path(), 4).openh264_enabled,
            "diske yazıldı"
        );
        set_enabled_in(&store, Some(t.path()), &m, false).unwrap();
        assert!(!Settings::load(t.path(), 4).openh264_enabled);
    }

    #[test]
    fn failed_save_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let m = install_test(t.path(), 52);
        // Ayar dosyasının yerinde bir dizin: yazılamaz.
        std::fs::create_dir(t.path().join("settings.json")).unwrap();
        let store = Mutex::new(Settings::default());
        assert!(set_enabled_in(&store, Some(t.path()), &m, true).is_err());
        assert!(!lock(&store).openh264_enabled);
    }

    #[test]
    fn remove_turns_it_off() {
        let t = tempfile::tempdir().unwrap();
        let m = install_test(t.path(), 53);
        let store = Mutex::new(Settings::default());
        set_enabled_in(&store, Some(t.path()), &m, true).unwrap();
        let uses = Arc::new(UseCounter::default());
        let g = uses.acquire();
        assert_eq!(
            remove_in(&store, Some(t.path()), &m, &uses),
            Err(ErrorCode::InUse)
        );
        assert!(lock(&store).openh264_enabled, "reddedilince değişmez");
        drop(g);
        remove_in(&store, Some(t.path()), &m, &uses).unwrap();
        assert!(!lock(&store).openh264_enabled);
        assert!(!Settings::load(t.path(), 4).openh264_enabled);
        assert_eq!(
            openh264::status(Some(t.path()), &m, false, false, None).state,
            St::NotInstalled
        );
    }

    #[test]
    fn one_download_at_a_time_and_cancel_reaches_it() {
        let rt = Openh264Runtime::default();
        assert!(!rt.downloading());
        let flag = rt.begin().unwrap();
        assert!(rt.downloading());
        assert!(rt.begin().is_none(), "ikincisi busy");
        rt.cancel();
        assert!(flag.load(Ordering::Relaxed));
        rt.end(Some(ErrorCode::Cancelled));
        assert!(!rt.downloading());
        assert_eq!(rt.last_error(), Some(ErrorCode::Cancelled));
        let _ = rt.begin().unwrap();
        rt.end(None);
        assert_eq!(rt.last_error(), None, "başarı eski hatayı siler");
        // İndirme yokken iptal bir şey yapmaz.
        rt.cancel();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn status_reports_runtime_state() {
        let t = tempfile::tempdir().unwrap();
        let store = Mutex::new(Settings::default());
        let rt = Openh264Runtime::default();
        let s = current_status(&rt, &store, Some(t.path()));
        assert_eq!(s.state, St::NotInstalled);
        let _f = rt.begin().unwrap();
        assert_eq!(
            current_status(&rt, &store, Some(t.path())).state,
            St::Downloading
        );
        rt.end(Some(ErrorCode::Network));
        let s = current_status(&rt, &store, Some(t.path()));
        assert_eq!(s.state, St::NotInstalled);
        assert_eq!(s.last_error, Some(ErrorCode::Network));
        // Durum sorgusu dizin oluşturmaz.
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0);
    }

    #[test]
    fn license_is_the_full_cisco_text() {
        let l = openh264_license();
        assert!(l.starts_with("-------------------------------------------------------\nAbout The Cisco-Provided Binary of OpenH264 Video Codec"));
        assert!(l.contains("Copyright © 2014 Cisco Systems, Inc."));
        assert!(l.contains("THIS PRODUCT IS LICENSED UNDER THE AVC PATENT PORTFOLIO LICENSE"));
        assert!(l.contains("as well as this last condition, in the EULA"));
        assert_eq!(l.len(), 4612);
    }
}
