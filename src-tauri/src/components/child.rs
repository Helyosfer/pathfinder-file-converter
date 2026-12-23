//! Bileşen indirme alt süreci: `pathfinder --pf-component openh264 <bileşen dizini>`.
//!
//! Ağa çıkan tek süreç budur (§4). Arayüz süreci bunu yalnızca kullanıcı indirmeyi onaylayınca
//! başlatır, ilerlemeyi okur ve iptalde öldürür; öldürülen sürecin geçici dosyalarını kendisi
//! siler. Kurulum kilidi (`flock`) alt süreçtedir: süreç ölünce çekirdek bırakır.
//!
//! Konuşma biçimi, işçininki gibi: alt süreç standart çıktıya satır satır JSON yazar
//! (`{"progress":0.42}`, `{"done":{…}}`, `{"failed":"hashMismatch"}`), başka hiçbir şey yazmaz.
//! Standart girdi kullanılmaz.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::net;
use super::openh264::{self, ErrorCode, Fetch, Installed, Manifest, OFFICIAL};

pub const FLAG: &str = "--pf-component";
/// Şimdilik tek bileşen.
pub const OPENH264: &str = "openh264";

/// Ana sürecin üst sınırı: alt sürecin kendi zaman aşımları (bağlantı 15 sn, bütün indirme
/// 5 dk) bir şekilde işlemezse bu süre sonunda öldürülür.
pub const PARENT_DEADLINE: Duration = Duration::from_secs(6 * 60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Msg {
    Progress(f32),
    Done(Installed),
    Failed(ErrorCode),
}

/// `main.rs`'in ilk işlerinden: bileşen kipindeyse işi yapıp çıkış kodunu döner, değilse `None`.
pub fn maybe_run() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(FLAG.as_ref()) {
        return None;
    }
    // Ana süreç ölürse (uygulama kapanırsa) indirme de durur; kilit çekirdekle bırakılır.
    #[cfg(target_os = "linux")]
    {
        let _ =
            rustix::process::set_parent_process_death_signal(Some(rustix::process::Signal::KILL));
    }
    let args: Vec<OsString> = args.collect();
    let mut out = std::io::stdout().lock();
    if !openh264::supported() {
        emit(&mut out, &Msg::Failed(ErrorCode::Unsupported));
        return Some(1);
    }
    let fetch = net::RealFetch::pinned(OFFICIAL.host);
    Some(serve(&args, &OFFICIAL, &fetch, &mut out))
}

fn emit(out: &mut dyn Write, m: &Msg) {
    if let Ok(line) = serde_json::to_string(m) {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

/// Alt sürecin yazabileceği tek yer: mutlak ve `…/components/openh264` ile biten bir yol.
fn check_dir(dir: &Path) -> Result<(), ErrorCode> {
    let ok = dir.is_absolute()
        && dir.file_name() == Some(OPENH264.as_ref())
        && dir.parent().and_then(Path::file_name) == Some("components".as_ref());
    if ok {
        Ok(())
    } else {
        Err(ErrorCode::Write)
    }
}

/// Alt sürecin işi: `args` = `[bileşen adı, bileşen dizini]`. Sonucu `out`'a JSON satırı olarak
/// yazar; çıkış kodu başarıda 0.
pub fn serve(args: &[OsString], m: &Manifest, fetch: &dyn Fetch, out: &mut dyn Write) -> i32 {
    let result = match args {
        [name, dir] if name == OPENH264 => {
            let dir = PathBuf::from(dir);
            check_dir(&dir).and_then(|()| {
                let mut last = -1.0f32;
                let mut progress = |p: f32| {
                    if p >= 1.0 || p - last >= 0.01 {
                        last = p;
                        emit(out, &Msg::Progress(p));
                    }
                };
                openh264::install(&dir, m, fetch, &AtomicBool::new(false), &mut progress)
            })
        }
        _ => Err(ErrorCode::Internal),
    };
    match result {
        Ok(done) => {
            emit(out, &Msg::Done(done));
            0
        }
        Err(code) => {
            emit(out, &Msg::Failed(code));
            1
        }
    }
}

/// Ana süreç: alt süreci başlatır ve bitmesini bekler. `cancel` kalkınca alt süreç öldürülür.
pub fn download(
    dir: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<Installed, ErrorCode> {
    let exe = std::env::current_exe().map_err(|_| ErrorCode::Internal)?;
    let mut cmd = Command::new(exe);
    cmd.arg(FLAG).arg(OPENH264).arg(dir);
    run_child(cmd, dir, cancel, progress, PARENT_DEADLINE)
}

/// `cmd` alt süreci başlatan komut (testler sahte bir süreç verir). İptal, süre aşımı ya da
/// çökmede süreç öldürülür ve `dir`'deki geçici dosyaları silinir.
pub fn run_child(
    mut cmd: Command,
    dir: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
    deadline: Duration,
) -> Result<Installed, ErrorCode> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|_| ErrorCode::Internal)?;
    let pid = child.id();
    let stdout = child.stdout.take().ok_or(ErrorCode::Internal)?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Ok(m) = serde_json::from_str::<Msg>(&line) {
                if tx.send(m).is_err() {
                    break;
                }
            }
        }
    });

    let start = Instant::now();
    let mut killed: Option<ErrorCode> = None;
    let result = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Msg::Progress(p)) => progress(p.clamp(0.0, 1.0)),
            Ok(Msg::Done(d)) => break Some(Ok(d)),
            Ok(Msg::Failed(code)) => break Some(Err(code)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if cancel.load(Ordering::Relaxed) {
                    killed = Some(ErrorCode::Cancelled);
                } else if start.elapsed() > deadline {
                    killed = Some(ErrorCode::Timeout);
                }
                if killed.is_some() {
                    let _ = child.kill();
                    break None;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break None,
        }
    };
    let _ = child.wait();
    match result {
        Some(r) => r,
        None => {
            // Öldürüldü ya da sonuç vermeden öldü: yarım kalan geçici dosyaları gitsin.
            openh264::remove_temps_of(dir, pid);
            Err(killed.unwrap_or(ErrorCode::Internal))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::openh264::tests::{bz2, fake_so, manifest_for, FakeFetch};
    use crate::components::openh264::{component_dir, inspect, OnDisk};

    fn lines(out: &[u8]) -> Vec<Msg> {
        String::from_utf8(out.to_vec())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|_| panic!("JSON değil: {l}")))
            .collect()
    }

    fn args(name: &str, dir: &Path) -> Vec<OsString> {
        vec![name.into(), dir.as_os_str().to_owned()]
    }

    #[test]
    fn serve_installs_and_reports_progress() {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        let so = fake_so(40);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let mut out = Vec::new();
        assert_eq!(
            serve(&args(OPENH264, &dir), &m, &FakeFetch::new(c), &mut out),
            0
        );
        let msgs = lines(&out);
        let Some(Msg::Done(done)) = msgs.last() else {
            panic!("{msgs:?}")
        };
        assert_eq!(done.sha256, m.so_sha256);
        assert!(msgs[..msgs.len() - 1]
            .iter()
            .all(|m| matches!(m, Msg::Progress(p) if (0.0..=1.0).contains(p))));
        assert!(msgs.len() >= 2, "en az bir ilerleme: {msgs:?}");
        assert!(matches!(inspect(&dir, &m), OnDisk::Installed(Some(_))));
    }

    #[test]
    fn serve_reports_failure_codes() {
        let t = tempfile::tempdir().unwrap();
        let dir = component_dir(t.path());
        let so = fake_so(41);
        let c = bz2(&so);
        let mut m = manifest_for(&so, &c);
        m.so_sha256 = manifest_for(b"x", b"y").so_sha256;
        let mut out = Vec::new();
        assert_ne!(
            serve(&args(OPENH264, &dir), &m, &FakeFetch::new(c), &mut out),
            0
        );
        assert_eq!(
            lines(&out).last(),
            Some(&Msg::Failed(ErrorCode::HashMismatch))
        );
    }

    #[test]
    fn serve_refuses_bad_arguments_without_network() {
        let t = tempfile::tempdir().unwrap();
        let so = fake_so(42);
        let c = bz2(&so);
        let m = manifest_for(&so, &c);
        let cases: Vec<(Vec<OsString>, ErrorCode)> = vec![
            (
                args("ffmpeg", &component_dir(t.path())),
                ErrorCode::Internal,
            ),
            (vec![OPENH264.into()], ErrorCode::Internal),
            (vec![], ErrorCode::Internal),
            (
                args(OPENH264, Path::new("goreli/components/openh264")),
                ErrorCode::Write,
            ),
            (args(OPENH264, t.path()), ErrorCode::Write),
            (
                args(OPENH264, &t.path().join("components/baska")),
                ErrorCode::Write,
            ),
            (
                {
                    let mut a = args(OPENH264, &component_dir(t.path()));
                    a.push("fazla".into());
                    a
                },
                ErrorCode::Internal,
            ),
        ];
        for (a, want) in cases {
            let f = FakeFetch::new(c.clone());
            let mut out = Vec::new();
            assert_ne!(serve(&a, &m, &f, &mut out), 0, "{a:?}");
            assert_eq!(lines(&out), [Msg::Failed(want)], "{a:?}");
            assert_eq!(f.calls.load(Ordering::Relaxed), 0, "{a:?}");
        }
        assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0);
    }

    #[test]
    fn messages_are_single_json_lines() {
        for (m, s) in [
            (Msg::Progress(0.5), r#"{"progress":0.5}"#),
            (Msg::Failed(ErrorCode::Tls), r#"{"failed":"tls"}"#),
        ] {
            assert_eq!(serde_json::to_string(&m).unwrap(), s);
        }
    }

    #[cfg(unix)]
    fn sh(script: &str, dir: &Path) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script).arg(dir);
        c
    }

    #[cfg(unix)]
    #[test]
    fn child_result_and_progress_are_passed_on() {
        let t = tempfile::tempdir().unwrap();
        let script = r#"echo '{"progress":0.25}'; echo 'gürültü'; echo '{"progress":0.5}'; echo '{"done":{"version":"2.7.0","sha256":"ab","installedAt":5}}'"#;
        let seen = std::sync::Mutex::new(Vec::new());
        let r = run_child(
            sh(script, t.path()),
            t.path(),
            &AtomicBool::new(false),
            &|p| seen.lock().unwrap().push(p),
            Duration::from_secs(10),
        );
        assert_eq!(
            r,
            Ok(Installed {
                version: "2.7.0".into(),
                sha256: "ab".into(),
                installed_at: 5
            })
        );
        assert_eq!(*seen.lock().unwrap(), [0.25, 0.5]);

        let r = run_child(
            sh(r#"echo '{"failed":"hashMismatch"}'; exit 1"#, t.path()),
            t.path(),
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_secs(10),
        );
        assert_eq!(r, Err(ErrorCode::HashMismatch));

        // Sonuç vermeden ölen süreç.
        let r = run_child(
            sh("exit 3", t.path()),
            t.path(),
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_secs(10),
        );
        assert_eq!(r, Err(ErrorCode::Internal));
    }

    #[cfg(unix)]
    #[test]
    fn cancel_kills_the_child_and_removes_its_temps() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        std::fs::write(dir.join(".pathfinder-component-1-0.tmp"), b"baskasinin").unwrap();
        // Alt süreç geçici dosyasını açmış, sonra takılmış.
        let script =
            r#"touch "$0/.pathfinder-component-$$-0.tmp"; echo '{"progress":0.1}'; exec sleep 30"#;
        let cancel = AtomicBool::new(false);
        let start = Instant::now();
        let r = run_child(
            sh(script, dir),
            dir,
            &cancel,
            &|_| cancel.store(true, Ordering::Relaxed),
            Duration::from_secs(60),
        );
        assert_eq!(r, Err(ErrorCode::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(10));
        let left: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            left,
            [".pathfinder-component-1-0.tmp"],
            "yalnızca o sürecinki silinir"
        );
    }

    #[cfg(unix)]
    #[test]
    fn stuck_child_is_killed_at_the_deadline() {
        let t = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let r = run_child(
            sh("exec sleep 30", t.path()),
            t.path(),
            &AtomicBool::new(false),
            &|_| {},
            Duration::from_millis(400),
        );
        assert_eq!(r, Err(ErrorCode::Timeout));
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
