//! Bulanık deneme: çok sayfalı TIFF ve hareketli GIF'leri bozar, PDF'e ve resme çevirir, küçültür; panik ve
//! uzun süren işleri sayar. `bulanik_resim <tur> <tohum> <dosya…>`; sorunlu dosyalar `PF_FUZZ_OUT`
//! klasörüne.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pf_convert::{compress, convert, Control, Options};
use pf_core::Format;

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// Birkaç baytı değiştirir, bir parçayı siler, yineler ya da dosyayı keser. TIFF'te değişikliklerin yarısı
/// etiketlere denk gelir: `tags` onların yerleridir.
fn damage(data: &mut Vec<u8>, tags: &[usize], r: &mut Rng) {
    for _ in 0..1 + r.next(6) {
        let n = data.len();
        if n < 16 {
            return;
        }
        let at = match r.next(2) {
            0 if !tags.is_empty() => (tags[r.next(tags.len())] + r.next(12)).min(n - 4),
            _ => r.next(n - 4),
        };
        match r.next(12) {
            0 => data.truncate(at),
            1 => {
                let len = r.next(64).min(n - at);
                data.drain(at..at + len);
            }
            2 => {
                let len = r.next(64).min(n - at);
                let part = data[at..at + len].to_vec();
                data.splice(at..at, part);
            }
            3 => data[at..at + 4].copy_from_slice(&(r.next(n) as u32).to_le_bytes()),
            4 => data[at..at + 4].fill(0xFF),
            5 => data[at..at + 4].fill(0),
            _ => data[at] = r.next(256) as u8,
        }
    }
}

/// Küçük uçlu TIFF'in etiket kayıtları.
fn tags(data: &[u8]) -> Vec<usize> {
    let u32_at = |i: usize| {
        let b = data.get(i..i + 4)?;
        Some(u32::from_le_bytes(b.try_into().unwrap()) as usize)
    };
    let mut out = Vec::new();
    if !data.starts_with(b"II*\0") {
        return out;
    }
    let mut at = u32_at(4).unwrap_or(0);
    while at != 0 && out.len() < 10_000 {
        let Some(n) = u32_at(at).map(|n| n & 0xFFFF) else {
            break;
        };
        out.extend((0..n).map(|i| at + 2 + i * 12));
        at = u32_at(at + 2 + n * 12).unwrap_or(0);
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let rounds: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(100);
    let seed: u64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(1);
    let sources: Vec<(PathBuf, Vec<u8>)> = args
        .map(|a| (PathBuf::from(&a), std::fs::read(&a).expect("dosya")))
        .collect();
    let keep = std::env::var_os("PF_FUZZ_OUT").map(PathBuf::from);
    let (next, panics, slow) = (
        AtomicUsize::new(0),
        AtomicUsize::new(0),
        AtomicUsize::new(0),
    );
    let results: Mutex<BTreeMap<String, usize>> = Mutex::default();
    let worst: Mutex<Duration> = Mutex::default();
    // `convert` paniği "bozuk dosya"ya çevirir: burada kancayla sayılır.
    static PANICS: AtomicUsize = AtomicUsize::new(0);
    std::panic::set_hook(Box::new(|p| {
        eprintln!("PANİK {p}");
        PANICS.fetch_add(1, Ordering::Relaxed);
    }));
    let work = |thread: u64| {
        let dir = tempfile::tempdir().expect("geçici klasör");
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            if n >= rounds {
                return;
            }
            let mut r = Rng((seed + n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let (name, good) = &sources[n % sources.len()];
            let mut data = good.clone();
            damage(&mut data, &tags(good), &mut r);
            let ext = name.extension().and_then(|e| e.to_str()).unwrap_or("bin");
            let src = dir.path().join(format!("a{thread}.{ext}"));
            std::fs::write(&src, &data).expect("yazma");
            let to = [Format::Pdf, Format::Png, Format::Jpeg, Format::Webp][r.next(4)];
            let cancel = AtomicBool::new(false);
            let ctl = Control::new(&cancel, &|_| {});
            let before = PANICS.load(Ordering::Relaxed);
            let start = Instant::now();
            let said = |what: &str, code: String| {
                *results
                    .lock()
                    .unwrap()
                    .entry(format!("{ext} {what} {code}"))
                    .or_default() += 1;
            };
            match convert(&src, to, &Options::default(), &ctl) {
                Ok(o) => said("çeviri", format!("tamam {:?}", o.notes)),
                Err(e) => said("çeviri", e.code().into()),
            }
            let limit = data.len() as u64 / 3;
            let budget = Duration::from_secs(3);
            // TIFF yazılamaz; arayüz gibi JPG istenir.
            let to = (ext == "tif").then_some(Format::Jpeg);
            match compress(&src, to, limit.max(1), None, budget, &ctl) {
                Ok(o) => {
                    let ok = o.after <= limit;
                    said("küçültme", if ok { "tamam" } else { "SINIR AŞILDI" }.into());
                }
                Err(e) => said("küçültme", e.code().into()),
            }
            let took = start.elapsed();
            let mut w = worst.lock().unwrap();
            *w = (*w).max(took);
            drop(w);
            let bad = PANICS.load(Ordering::Relaxed) > before;
            panics.fetch_add(usize::from(bad), Ordering::Relaxed);
            slow.fetch_add(
                usize::from(took > Duration::from_secs(20)),
                Ordering::Relaxed,
            );
            if bad || took > Duration::from_secs(20) {
                if let Some(k) = &keep {
                    let _ = std::fs::write(k.join(format!("{seed}-{n}.{ext}")), &data);
                }
            }
            clear(dir.path());
        }
    };
    std::thread::scope(|s| {
        for t in 0..4 {
            let work = &work;
            s.spawn(move || work(t));
        }
    });
    for (what, n) in results.into_inner().unwrap() {
        println!("{n:6}  {what}");
    }
    println!(
        "tur {rounds}, panik {}, 20 sn'yi aşan {}, en uzun {:?}",
        panics.into_inner(),
        slow.into_inner(),
        worst.into_inner().unwrap()
    );
}

/// Bir turun dosyalarını siler; geçici dosya kalmışsa söyler.
fn clear(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "tmp") {
            println!("ARTIK {}", p.display());
        }
        let _ = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
    }
}
