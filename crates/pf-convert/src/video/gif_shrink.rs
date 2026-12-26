//! Hareketli GIF'i hareketini koruyarak bir boyut sınırına sığdırma.
//!
//! Her denemede bütün kareler dönüştürmedeki palet ve titreşim ayarıyla yeniden kodlanır. İlk deneme
//! kaynağın boyunda ve bütün karelerledir: yalnız karelerin farkı saklandığından çoğu GIF böyle bile
//! küçülür (ölçülen ekran kaydı 1,40 MB → 0,28 MB). Sığmazsa bütçe (tutulan pikselin oranı) azaltılır:
//! sık karelerin yarısı atılır, boyut küçülür, renk azalır ([`plan`]). Dosya boyunun bütçenin bir
//! kuvvetiyle değiştiği varsayılır; son iki ölçümden öğrenilir ve sınıra sığan en büyük bütçe aranır.

use std::collections::btree_map::{BTreeMap, Entry};
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use pf_core::Format;

use super::ffmpeg::{self, args, Job, Reporter, Stdout};
use super::settings::{GIF_PALETTEGEN, GIF_PALETTEUSE};
use super::{keep_frame_times, produced, tail};
use crate::compress::Method;
use crate::motion::Gif;
use crate::write::TempFile;
use crate::{Control, ConvertError};

const MAX_TRIES: usize = 9;
/// Kısa kenar bunun altına inmez (kaynak zaten küçük değilse).
const MIN_SIDE: u32 = 48;
/// Sınırın bu oranını dolduran sonuç yeterince iyidir.
const FULL_ENOUGH: f64 = 0.9;
/// Tuvali bundan büyük GIF açılmaz (ffmpeg her karede tuvalin birkaç kopyasını tutar).
const MAX_PIXELS: &str = "40000000";
/// Palet en çok bu kadar kareden çıkarılır.
const PALETTE_FRAMES: usize = 120;

/// Bir denemenin ayarı.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Plan {
    width: u32,
    height: u32,
    /// Her kaç kareden birinin tutulduğu.
    every: u32,
    colors: u32,
}

/// Bütçeye (1 = kaynağın bütün pikselleri) göre ayar. Saniyede 20'den çok karede önce karelerin yarısı
/// atılır: 10 kare ve üstü akıcı görünür, boyut ise okunabilirliği taşır.
fn plan(gif: &Gif, budget: f64) -> Plan {
    let fps = 1.0 / gif.step;
    let every = match budget {
        b if b < 0.2 && fps >= 20.0 => 3,
        b if b < 0.8 && fps >= 20.0 => 2,
        b if b < 0.25 && fps >= 12.0 => 2,
        _ => 1,
    };
    let short = f64::from(gif.width.min(gif.height).max(1));
    let least = (f64::from(MIN_SIDE) / short).min(1.0);
    let scale = (budget * f64::from(every)).sqrt().clamp(least, 1.0);
    let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
    Plan {
        width: side(gif.width),
        height: side(gif.height),
        every,
        colors: match budget {
            b if b >= 0.5 => 256,
            b if b >= 0.1 => 128,
            _ => 64,
        },
    }
}

/// Sığmayan ve sığan bütçelerle ölçülen boyutlarından sonraki bütçe; aralık kapandıysa `None`.
fn next_budget(tried: &[(f64, f64)], limit: f64) -> Option<f64> {
    let target = limit * 0.95;
    let too_big = tried.iter().filter(|t| t.1 > limit);
    let fits = tried.iter().filter(|t| t.1 <= limit);
    // En küçük sığmayan her zaman vardır: ilk deneme sığsaydı aranmazdı.
    let &(high, big) = too_big.clone().min_by(|a, b| a.0.total_cmp(&b.0))?;
    if let Some(&(low, small)) = fits.max_by(|a, b| a.0.total_cmp(&b.0)) {
        if high / low < 1.08 {
            return None;
        }
        let part = (target / small).ln() / (big / small).ln();
        let b = low * (high / low).powf(part.clamp(0.1, 0.9));
        return Some(b);
    }
    // Boyut ~ bütçeᵖ; iki ölçüm varsa p onlardan.
    let mut p = 1.0;
    let mut sizes = too_big.collect::<Vec<_>>();
    sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let [&(b1, s1), &(b2, s2), ..] = sizes[..] {
        p = ((s2 / s1).ln() / (b2 / b1).ln()).clamp(0.4, 1.4);
    }
    Some(high * (target / big).powf(1.0 / p).min(0.85))
}

/// `src`'yi en çok `limit` bayta sığdırır. Çıktı geçici dosyadadır; adını çağıran verir.
pub(crate) fn run(
    src: &Path,
    gif: &Gif,
    limit: u64,
    deadline: Instant,
    dir: &Path,
    ctl: &Control<'_>,
) -> Result<(TempFile, Method), ConvertError> {
    let shrink = Shrink {
        bin: ffmpeg::locate()?,
        input: source(src)?,
        gif,
        limit,
        dir,
        rep: Reporter::new(ctl, 0.02),
    };
    let mut palettes: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut tried: Vec<(f64, f64)> = Vec::new();
    let mut best: Option<(f64, TempFile, Plan)> = None;
    let mut last = None;
    let mut budget = 1.0;
    for n in 0..MAX_TRIES {
        ctl.check()?;
        if n + 1 == MAX_TRIES && best.is_none() {
            // Son deneme her durumda en küçük ayarla.
            budget = 0.0;
        }
        let mut p = plan(gif, budget);
        if last == Some(p) {
            if best.is_some() || p == plan(gif, 0.0) {
                break;
            }
            // Bütçe değişti ama ayar aynı kaldı (ör. kareler zaten yarıya indi, boyut hâlâ tam).
            while last == Some(p) {
                budget *= 0.9;
                p = plan(gif, budget);
            }
        }
        last = Some(p);
        // İlerleme: kalan yolun her denemede üçte biri.
        let at = |n: i32| 0.95 - 0.93 * (2.0f32 / 3.0).powi(n);
        let palette = match palettes.entry(p.colors) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(shrink.palette(p.colors)?),
        };
        let range = (at(n as i32), at(n as i32 + 1));
        let (tmp, size) = shrink.encode(palette, p, range)?;
        tried.push((budget, size));
        if size <= limit as f64 {
            if best.as_ref().is_none_or(|b| budget > b.0) {
                best = Some((budget, tmp, p));
            }
            if budget >= 1.0 || size >= limit as f64 * FULL_ENOUGH {
                break;
            }
        }
        let late = Instant::now() >= deadline;
        if late && best.is_some() {
            break;
        }
        let Some(b) = next_budget(&tried, limit as f64) else {
            break;
        };
        // Süre dolduysa ve hiç sığan yoksa daha büyük adımlarla inilir.
        budget = if late { b * 0.6 } else { b };
    }
    let (_, tmp, p) = best.ok_or(ConvertError::CannotReach)?;
    let smaller = (p.width, p.height) != (gif.width, gif.height);
    let method = match (smaller, p.every > 1) {
        (true, true) => Method::FramesResized,
        (true, false) => Method::Resized,
        (false, true) => Method::Frames,
        (false, false) if shrink.same_frames(src, tmp.path())? => Method::Lossless,
        (false, false) => Method::Lossy,
    };
    Ok((tmp, method))
}

fn source(src: &Path) -> Result<Vec<OsString>, ConvertError> {
    let mut a = args(["-protocol_whitelist", "file"]);
    a.extend(args(["-max_pixels", MAX_PIXELS, "-f", "gif", "-i"]));
    a.push(ffmpeg::file_arg(src)?);
    Ok(a)
}

struct Shrink<'a> {
    bin: std::path::PathBuf,
    input: Vec<OsString>,
    gif: &'a Gif,
    limit: u64,
    dir: &'a Path,
    rep: Reporter<'a>,
}

impl Shrink<'_> {
    /// Eşit aralıklı karelerden palet (PNG). Az renkli GIF'te kaynağın renkleri aynen çıkar. `palettegen`
    /// sonucu en sonda verdiğinden işin sürdüğü ayrıca bildirilir.
    fn palette(&self, colors: u32) -> Result<Vec<u8>, ConvertError> {
        let nth = self.gif.frames.div_ceil(PALETTE_FRAMES);
        let mut a = self.input.clone();
        a.extend(args([
            "-filter:0",
            &format!("select='not(mod(n\\,{nth}))',{GIF_PALETTEGEN}:max_colors={colors}"),
            "-frames:0",
            "1",
            "-c:0",
            "png",
            "-f",
            "image2pipe",
            "pipe:1",
        ]));
        let job = Job {
            args: a,
            stdout: Stdout::Capture,
            stdin: None,
            range: (0.0, 0.0),
            duration: None,
            h264: None,
        };
        let ctl = self.rep.control();
        let done = ctl.keep_alive(self.rep.last(), Duration::from_secs(300), || {
            ffmpeg::run(&self.bin, job, &self.rep)
        })?;
        if done.stdout.is_empty() {
            return Err(ConvertError::Decode);
        }
        Ok(done.stdout)
    }

    /// İki dosyanın kareleri ve zamanları aynı mı (az renkli GIF'te sık).
    fn same_frames(&self, a: &Path, b: &Path) -> Result<bool, ConvertError> {
        let frames = |p: &Path| {
            let mut a = source(p)?;
            a.extend(args(["-f", "framemd5", "pipe:1"]));
            let job = Job {
                args: a,
                stdout: Stdout::Capture,
                stdin: None,
                range: (0.0, 0.0),
                duration: None,
                h264: None,
            };
            let ctl = self.rep.control();
            ctl.keep_alive(self.rep.last(), Duration::from_secs(300), || {
                ffmpeg::run(&self.bin, job, &self.rep)
            })
            .map(|d| d.stdout)
        };
        Ok(frames(a)? == frames(b)?)
    }

    /// Dosya ve boyu. Sınırı çok aşan deneme yarıda kesilir; boyu o ana dek yazılan süreden kestirilir.
    fn encode(
        &self,
        palette: &[u8],
        p: Plan,
        range: (f32, f32),
    ) -> Result<(TempFile, f64), ConvertError> {
        let mut a = self.input.clone();
        a.extend(args([
            "-protocol_whitelist",
            "pipe",
            "-f",
            "png_pipe",
            "-i",
            "pipe:0",
        ]));
        // Son kare hep kalır: bitişteki bekleme kaybolmaz.
        let select = match p.every {
            1 => String::new(),
            k => format!(
                "select='not(n)+not(mod({}-n\\,{k}))',",
                self.gif.frames.saturating_sub(1)
            ),
        };
        let repeat = self.gif.repeat.map_or(-1, i32::from);
        a.extend(args([
            "-filter_complex",
            &format!(
                "[0:0]{select}scale={}:{}:flags=lanczos[x];[x][1:v]{GIF_PALETTEUSE}[o]",
                p.width, p.height
            ),
            "-map",
            "[o]",
            "-loop",
            &repeat.to_string(),
            "-fs",
            &self.limit.saturating_mul(4).max(1 << 20).to_string(),
        ]));
        a.extend(keep_frame_times(0));
        let tmp = TempFile::create(self.dir)?;
        a.extend(tail(Format::Gif, &tmp, 0)?);
        let done = ffmpeg::run(
            &self.bin,
            Job {
                args: a,
                stdout: Stdout::Progress,
                stdin: Some(palette),
                range,
                duration: Some(self.gif.seconds),
                h264: None,
            },
            &self.rep,
        )?;
        produced(&done, &tmp)?;
        let size = std::fs::metadata(tmp.path())
            .map_err(|e| ConvertError::from_write(&e))?
            .len();
        let mut size = size as f64;
        if size > self.limit as f64 {
            let written = done.out_time_us.unwrap_or(0) as f64 / 1e6;
            size /= (written / self.gif.seconds).clamp(0.02, 1.0);
        }
        Ok((tmp, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gif(width: u32, height: u32, step: f64) -> Gif {
        Gif {
            width,
            height,
            frames: 60,
            repeat: Some(0),
            seconds: 60.0 * step,
            step,
        }
    }

    #[test]
    fn less_budget_never_means_more_pixels() {
        for step in [0.03, 0.05, 0.08, 0.2] {
            let g = gif(800, 600, step);
            assert_eq!(
                plan(&g, 1.0),
                Plan {
                    width: 800,
                    height: 600,
                    every: 1,
                    colors: 256
                }
            );
            let kept = |b: f64| {
                let p = plan(&g, b);
                // Atılan karelerden sonra saniyede en az 5 kare kalır.
                assert!(p.every == 1 || step * f64::from(p.every) <= 0.2);
                f64::from(p.width * p.height) / f64::from(p.every) * f64::from(p.colors)
            };
            let steps: Vec<f64> = (0..=100).map(|i| kept(f64::from(i) / 100.0)).collect();
            assert!(steps.windows(2).all(|w| w[0] <= w[1] * 1.02), "{steps:?}");
        }
        // Kısa kenar 48'in altına inmez; zaten küçük olan küçülmez.
        assert_eq!(plan(&gif(960, 480, 0.1), 0.0).height, 48);
        assert_eq!(plan(&gif(30, 20, 0.1), 0.0).width, 30);
    }

    #[test]
    fn the_search_closes_in_on_the_limit() {
        for power in [0.45, 1.0, 1.3] {
            // Boyut = 10 MB × bütçeᵖ, sınır 1 MB.
            let size = |b: f64| 1e7 * b.powf(power);
            let mut tried = vec![(1.0, size(1.0))];
            while tried.len() < MAX_TRIES {
                let Some(b) = next_budget(&tried, 1e6) else {
                    break;
                };
                assert!(b > 0.0 && b < 1.0);
                tried.push((b, size(b)));
                if (0.9e6..=1e6).contains(&size(b)) {
                    break;
                }
            }
            let best = tried.iter().map(|t| t.1).filter(|&s| s <= 1e6);
            assert!(best.fold(0.0, f64::max) > 0.8e6, "{power}: {tried:?}");
        }
    }
}
