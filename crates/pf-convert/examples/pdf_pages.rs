//! Geliştirme için komut satırı:
//! - `pdf_pages info <pdf>`: sayfa sayısı ve boyutları
//! - `pdf_pages thumbs <pdf> <klasör> [kenar]`: bütün sayfaların küçük resmi
//! - `pdf_pages single|each <klasör> <pdf[:sayfalar]>…`: sayfalar `3`, `2-5`, `7r90` gibi, virgülle
//!   ayrılmış; yazılmazsa hepsi
//!
//! Sonuç tek satır JSON'dur (ölçüm betikleri için).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use pf_convert::pdf_pages::{assemble, info, thumbnails, Mode, PageRef};
use pf_convert::{Control, ConvertError, Options};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cancel = AtomicBool::new(false);
    let ctl = Control::new(&cancel, &|_| {});
    let started = Instant::now();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["info", src] => info(Path::new(src)).map(|i| {
            format!(
                "\"pages\":{},\"signed\":{},\"drawn\":{},\"same\":{}",
                i.pages.len(),
                i.signed,
                i.pages.iter().filter(|p| p.thumb.is_some()).count(),
                i.pages.iter().zip(0u32..).all(|(p, n)| p.thumb == Some(n)),
            )
        }),
        ["thumbs", src, dir, ref rest @ ..] => {
            let side = rest.first().and_then(|s| s.parse().ok()).unwrap_or(280);
            info(Path::new(src)).and_then(|i| {
                let pages: Vec<u32> = i.pages.iter().filter_map(|p| p.thumb).collect();
                let (mut ok, mut bytes) = (0, 0);
                thumbnails(Path::new(src), &pages, side, &ctl, &mut |n, jpeg| {
                    if let Some(j) = jpeg {
                        (ok, bytes) = (ok + 1, bytes + j.len());
                        std::fs::write(Path::new(dir).join(format!("{:05}.jpg", n + 1)), j)
                            .expect("yazılamadı");
                    }
                })?;
                Ok(format!("\"drawn\":{ok},\"bytes\":{bytes}"))
            })
        }
        [mode @ ("single" | "each"), dir, ref specs @ ..] if !specs.is_empty() => {
            let mode = if mode == "each" {
                Mode::Each
            } else {
                Mode::Single
            };
            run(mode, dir, specs, &ctl)
        }
        _ => {
            eprintln!("kullanım: pdf_pages info|thumbs|single|each …");
            std::process::exit(2);
        }
    };
    let ms = started.elapsed().as_millis();
    match done {
        Ok(s) => println!("{{{s},\"ms\":{ms}}}"),
        Err(e) => {
            println!("{{\"error\":\"{}\",\"ms\":{ms}}}", e.code());
            std::process::exit(1);
        }
    }
}

fn run(mode: Mode, dir: &str, specs: &[&str], ctl: &Control<'_>) -> Result<String, ConvertError> {
    let mut sources = Vec::new();
    let mut pages = Vec::new();
    for (source, spec) in specs.iter().enumerate() {
        let (path, list) = match spec.rsplit_once(".pdf:") {
            Some((p, l)) => (PathBuf::from(format!("{p}.pdf")), Some(l)),
            None => (PathBuf::from(spec), None),
        };
        let mut add = |page: usize, rotate| {
            pages.push(PageRef {
                source,
                page,
                rotate,
            })
        };
        match list {
            None => (0..info(&path)?.pages.len()).for_each(|p| add(p, 0)),
            Some(list) => {
                for item in list.split(',') {
                    let (range, turn) = item.split_once('r').unwrap_or((item, "0"));
                    let (a, b) = range.split_once('-').unwrap_or((range, range));
                    let n = |s: &str| s.parse::<usize>().expect("sayfa");
                    let turn = turn.parse().expect("açı");
                    (n(a)..=n(b)).for_each(|p| add(p - 1, turn));
                }
            }
        }
        sources.push(path);
    }
    let opts = Options {
        out_dir: Some(dir.into()),
        ..Options::default()
    };
    let out = assemble(&sources, &[], &pages, mode, &opts, ctl)?;
    let file = out.dir.as_ref().unwrap_or(&out.files[0]);
    Ok(format!(
        "\"file\":{:?},\"files\":{},\"notes\":{:?}",
        file.to_string_lossy(),
        out.files.len(),
        out.notes
    ))
}
