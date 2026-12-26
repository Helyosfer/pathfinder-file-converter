//! Geliştirme için komut satırı: `cargo run --release -p pf-convert --example convert -- <dosya> <hedef-uzantı>`

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use pf_convert::{convert, Control, Options};
use pf_core::Format;

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(src), Some(to)) = (args.next(), args.next()) else {
        eprintln!("kullanım: convert <dosya> <hedef-uzantı>");
        std::process::exit(2);
    };
    let Some(to) = Format::from_ext(&to) else {
        eprintln!("bilinmeyen hedef: {to}");
        std::process::exit(2);
    };
    let cancel = AtomicBool::new(false);
    let started = Instant::now();
    let res = convert(
        std::path::Path::new(&src),
        to,
        &Options::default(),
        &Control::new(&cancel, &|_| {}),
    );
    match res {
        Ok(out) => {
            for f in &out.files {
                println!("{}", f.display());
            }
            eprintln!(
                "{} ms, not: {}",
                started.elapsed().as_millis(),
                out.notes.join(",")
            );
        }
        Err(e) => {
            eprintln!("hata ({}): {e}", e.code());
            std::process::exit(1);
        }
    }
}
