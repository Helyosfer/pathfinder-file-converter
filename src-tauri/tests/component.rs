//! Bileşen indirme alt süreci: gerçek uygulama ikilisi `--pf-component` ile başlatılır.
//! Normal testler ağa çıkmaz (bağımsız değişkenler ağdan önce reddedilir). Gerçek indirme
//! `#[ignore]`'lu testte ve yalnızca elle çalıştırılır:
//! `cargo test -p pathfinder --test component -- --ignored`.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use pathfinder_lib::components::child::{run_child, Msg, FLAG, OPENH264};
use pathfinder_lib::components::openh264::{
    self, component_dir, inspect, ErrorCode, OnDisk, OFFICIAL,
};

fn run(args: &[&std::ffi::OsStr]) -> (Option<i32>, Vec<Msg>) {
    let out = Command::new(env!("CARGO_BIN_EXE_pathfinder"))
        .arg(FLAG)
        .args(args)
        .output()
        .unwrap();
    let msgs = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|_| panic!("JSON değil: {l}")))
        .collect();
    (out.status.code(), msgs)
}

#[test]
fn bad_arguments_are_refused_before_any_network() {
    let t = tempfile::tempdir().unwrap();
    let dir = component_dir(t.path());
    for (args, want) in [
        (
            vec!["ffmpeg".as_ref(), dir.as_os_str()],
            ErrorCode::Internal,
        ),
        (vec![OPENH264.as_ref()], ErrorCode::Internal),
        (
            vec![OPENH264.as_ref(), "components/openh264".as_ref()],
            ErrorCode::Write,
        ),
        (
            vec![OPENH264.as_ref(), t.path().as_os_str()],
            ErrorCode::Write,
        ),
    ] {
        // Bileşen yalnızca Linux x86_64'te var; başka yerde argümana bakılmadan reddedilir.
        let want = if openh264::supported() {
            want
        } else {
            ErrorCode::Unsupported
        };
        let (code, msgs) = run(&args);
        assert_eq!(code, Some(1), "{args:?}");
        assert_eq!(msgs, [Msg::Failed(want)], "{args:?}");
    }
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0);
}

fn sha256_file(p: &Path) -> String {
    let out = Command::new("sha256sum").arg(p).output().unwrap();
    String::from_utf8(out.stdout).unwrap()[..64].to_string()
}

/// Cisco'dan gerçek indirme (kullanıcının "İndir" düğmesiyle aynı yol: alt süreç, sabit adres,
/// hash doğrulaması, atomik kurulum). Ağ ister; elle çalıştırılır.
#[test]
#[ignore = "gerçek ağ: ciscobinary.openh264.org"]
fn real_download_from_cisco() {
    let t = tempfile::tempdir().unwrap();
    let dir = component_dir(t.path());
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pathfinder"));
    cmd.arg(FLAG).arg(OPENH264).arg(&dir);
    let seen = std::sync::Mutex::new(Vec::new());
    let done = run_child(
        cmd,
        &dir,
        &AtomicBool::new(false),
        &|p| seen.lock().unwrap().push(p),
        Duration::from_secs(6 * 60),
    )
    .expect("indirme");
    assert_eq!(done.version, "2.7.0");
    assert_eq!(done.sha256, OFFICIAL.so_sha256);
    let so = dir.join(OFFICIAL.file_name);
    assert_eq!(std::fs::metadata(&so).unwrap().len(), OFFICIAL.so_size);
    assert_eq!(sha256_file(&so), OFFICIAL.so_sha256);
    assert!(matches!(
        inspect(&dir, &OFFICIAL),
        OnDisk::Installed(Some(_))
    ));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.last(), Some(&1.0));
    eprintln!(
        "indirildi: {} bayt, sha256 {}, {} ilerleme olayı",
        OFFICIAL.so_size,
        sha256_file(&so),
        seen.len()
    );
}
