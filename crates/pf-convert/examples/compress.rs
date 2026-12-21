//! Geliştirme için komut satırı:
//! `cargo run --release -p pf-convert --example compress -- <dosya> <en-çok-bayt> [süre-sn] [çıktı-klasörü]`
//!
//! Sonucu tek satır JSON olarak standart çıktıya yazar (ölçüm betikleri için):
//! `{"file":…,"before":…,"after":…,"method":…,"ms":…}` ya da `{"error":"<kod>","ms":…}`.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use pf_convert::{compress, Control};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(src), Some(max)) = (
        args.first(),
        args.get(1).and_then(|m| m.parse::<u64>().ok()),
    ) else {
        eprintln!("kullanım: compress <dosya> <en-çok-bayt> [süre-sn] [çıktı-klasörü]");
        std::process::exit(2);
    };
    let budget = Duration::from_secs(args.get(2).and_then(|s| s.parse().ok()).unwrap_or(15));
    let out_dir = args.get(3).map(Path::new);
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let res = compress(
        Path::new(src),
        None,
        max,
        out_dir,
        budget,
        &Control::new(&cancel, &|_| {}),
    );
    let ms = started.elapsed().as_millis();
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    match res {
        Ok(o) => println!(
            "{{\"file\":\"{}\",\"before\":{},\"after\":{},\"method\":\"{:?}\",\"ms\":{ms}}}",
            esc(&o.file.to_string_lossy()),
            o.before,
            o.after,
            o.method
        ),
        Err(e) => {
            println!("{{\"error\":\"{}\",\"ms\":{ms}}}", e.code());
            std::process::exit(1);
        }
    }
}
