//! Dönüştürme motoru. Kaynak dosyayı okur, istenen biçime çevirir ve sonucu kaynağın yanına
//! (ya da `Options::out_dir` klasörüne) yazar. Kaynak hiçbir durumda değiştirilmez; yarım kalan iş arkasında dosya bırakmaz.

mod audio;
mod avif;
mod clock;
mod color;
mod compress;
mod ebook;
mod error;
mod heic;
mod isobmff;
pub mod journal;
mod jxl;
mod motion;
mod pdf_in;
mod pdf_out;
pub mod pdf_pages;
mod raster;
mod subtitle;
mod svg;
mod tiff_pages;
mod tonemap;
mod video;
mod webp_anim;
pub use video::gpu::{
    probe_bundled_gpu, probe_gpu, Gpu, GpuApi, GpuSlot, HwVideo, SlotError, WhenBusy,
};
pub use video::thumbnail;
mod metadata;
mod office;
pub mod openh264;
#[cfg(windows)]
pub mod win;
mod write;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pf_core::{detect, is_supported, Format};

pub use compress::{compress, compress_with, CompressOutput, Method};
pub use ebook::{ebook_cover, ebook_preview, EbookCover, EbookOptions};
pub use error::ConvertError;
pub use pf_office::{ChapterLayout, EbookPreview};
pub use subtitle::{has_times, needs_utf8};

#[derive(Debug, Clone)]
pub struct Options {
    pub jpeg_quality: u8,
    pub webp_quality: f32,
    pub avif_quality: u8,
    /// PDF sayfasının resme çevrilirken büyütülme oranı (1.0 = 72 dpi).
    pub pdf_scale: f32,
    /// Çıktının yazılacağı klasör; `None` = kaynağın yanına. Ad seçme, üzerine yazmama ve
    /// yarım dosya bırakmama kuralları burada da aynen geçerlidir. Klasör yoksa `Write`.
    pub out_dir: Option<PathBuf>,
    /// Kaynağın kişisel ya da tanımlayıcı bilgileri çıktıya taşınsın mı: fotoğrafın EXIF'i (konum,
    /// cihaz, tarih), video kapsayıcısının genel ve akış etiketleri, ses etiketleri ve kapak resmi, PDF
    /// belge bilgileri. Varsayılan `false`: hepsi atılır; oynatma ve gösterim için gereken teknik alanlar
    /// (yön, renk, kanal düzeni, dil, bölüm zamanları) kalır. Uygulamada yalnızca gelişmiş modda açılabilir.
    pub keep_metadata: bool,
    /// İsteğe bağlı H.264 bileşeni (Cisco OpenH264, doğrulanmış mühürlü kopya). `None` ise H.264
    /// CPU kodlaması gereken dönüşümler ffmpeg başlatılmadan `NeedsH264` ile biter; GPU
    /// kodlaması ve H.264 gerektirmeyen rotalar etkilenmez.
    pub h264: Option<Arc<openh264::H264Codec>>,
    /// Ekran kartı doluyken bileşensiz iş ne yapsın (`h264` varsa iş beklemeden CPU'ya geçer).
    pub when_busy: WhenBusy,
    /// E-kitap ayarları (EPUB'a çevirirken); `None` ise kitabı bütünüyle belge belirler.
    pub ebook: Option<EbookOptions>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            jpeg_quality: 88,
            webp_quality: 85.0,
            avif_quality: 75,
            pdf_scale: 2.0,
            out_dir: None,
            keep_metadata: false,
            h264: None,
            when_busy: WhenBusy::Wait,
            ebook: None,
        }
    }
}

/// İptal bayrağı ve bildirimler.
pub struct Control<'a> {
    pub cancel: &'a AtomicBool,
    /// İlerleme, 0.0–1.0.
    pub progress: &'a (dyn Fn(f32) + Sync),
    /// GPU kilidi alındı, donanım denemesi şimdi başlıyor (beklerken çağrılmaz).
    pub gpu_started: &'a (dyn Fn() + Sync),
    /// İş ekran kartı sırasını bekliyor. Bekleme sürdükçe yaklaşık saniyede bir yinelenir: işçiyi
    /// izleyen süreç beklemeyi donmadan ayırabilsin.
    pub gpu_waiting: &'a (dyn Fn() + Sync),
    /// Çok sayfalı çıktı için klasör açıldı. Dönüşüm dışarıdan öldürülürse (ayrı süreçte
    /// çalışırken) yarım klasörü çağıran temizleyebilsin diye hemen bildirilir.
    pub dir_created: &'a (dyn Fn(&Path) + Sync),
}

impl<'a> Control<'a> {
    /// Klasör bildirimi gerekmeyen çağıranlar için.
    pub fn new(cancel: &'a AtomicBool, progress: &'a (dyn Fn(f32) + Sync)) -> Self {
        Control {
            cancel,
            progress,
            gpu_started: &|| {},
            gpu_waiting: &|| {},
            dir_created: &|_| {},
        }
    }

    /// İlerleme veremeyen tek ve uzun bir çağrı sürerken `at` ilerlemesini yineler: işçiyi izleyen
    /// süreç sessizliği donma saymasın. En çok `limit` kadar; sonra susar ve gerçekten donmuş bir
    /// iş yine yakalanır. Bozuk dosyada donabilen çözücüler için kullanılmaz.
    pub(crate) fn keep_alive<T>(&self, at: f32, limit: Duration, work: impl FnOnce() -> T) -> T {
        const PERIOD: Duration = Duration::from_millis(500);
        // `work` panik etse de düşer, bekleyen iş parçacığı biter.
        let (alive, done) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            s.spawn(move || {
                let start = Instant::now();
                while start.elapsed() < limit
                    && done.recv_timeout(PERIOD) == Err(RecvTimeoutError::Timeout)
                {
                    (self.progress)(at);
                }
            });
            let _alive = alive;
            work()
        })
    }

    fn check(&self) -> Result<(), ConvertError> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(ConvertError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Yazılan dosyalar (çok sayfalı çıktıda sayfa sırasıyla).
    pub files: Vec<PathBuf>,
    /// Çok sayfalı çıktının klasörü; tek dosyada `None`.
    pub dir: Option<PathBuf>,
    /// Kaynakta olup çıktıda olmayan ya da değişen şeylerin kodları.
    pub notes: Vec<&'static str>,
}

/// `src` dosyasını `to` biçimine çevirir. Kaynak biçim her seferinde dosyanın içeriğinden
/// yeniden bulunur; çağıranın söylediğine güvenilmez.
///
/// Çözücülerden birinin bozuk bir dosyada panik etmesi uygulamayı düşürmez: panik burada
/// "bozuk dosya" hatasına çevrilir. Geçici dosyalar ve yarım klasörler, yığın çözülürken
/// `Drop` ile temizlenir.
pub fn convert(
    src: &Path,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
) -> Result<Output, ConvertError> {
    convert_with_gpu(src, to, opts, ctl, HwVideo::Off, None)
}

/// İşçinin önceden sınanmış ekran kartıyla çağırdığı dönüşüm. Diğer biçimleri etkilemez.
pub fn convert_with_gpu(
    src: &Path,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
    hw: HwVideo,
    gpu: Option<&Gpu>,
) -> Result<Output, ConvertError> {
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let hw = video::Hw {
            mode: hw,
            gpu,
            when_busy: opts.when_busy,
        };
        convert_inner(src, to, opts, ctl, hw)
    }))
    .unwrap_or(Err(ConvertError::Decode))?;
    // Çıktı 0600 yazıldı; şimdi kaynağınkinden geniş olmayan iznini alır.
    write::settle_permissions(src, &out.files, out.dir.as_deref());
    Ok(out)
}

fn convert_inner(
    src: &Path,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
    hw: video::Hw<'_>,
) -> Result<Output, ConvertError> {
    let from = detect(src)?.format;
    // Altyazı kendi biçimine de yazılır: harflerinin kodlaması düzelir.
    let rewritten = from == to && from.kind() == pf_core::Kind::Subtitle;
    if !is_supported(from, to) && !rewritten {
        return Err(ConvertError::Unsupported);
    }
    let dir = match &opts.out_dir {
        Some(d) => d.as_path(),
        None => src.parent().ok_or(ConvertError::Write)?,
    };
    let stem = src.file_stem().ok_or(ConvertError::Write)?;
    ctl.check()?;
    (ctl.progress)(0.05);

    match from {
        // Video kaynakları ve M4A (AAC) çıktısı ffmpeg ile.
        _ if from.kind() == pf_core::Kind::Video || to == Format::M4a => video::convert(
            src,
            from,
            to,
            ctl,
            dir,
            stem,
            hw,
            opts.keep_metadata,
            opts.h264.as_deref(),
        ),
        _ if from.kind() == pf_core::Kind::Audio => {
            audio::convert(src, to, ctl, dir, stem, opts.keep_metadata)
        }
        _ if from.kind() == pf_core::Kind::Subtitle => {
            subtitle::convert(src, from, to, ctl, dir, stem)
        }
        // E-kitabı her zaman kendi motorumuz yazar.
        _ if to == Format::Epub => ebook::convert(src, from, opts.ebook.as_ref(), ctl, dir, stem),
        Format::Docx | Format::Xlsx | Format::Pptx | Format::Odt | Format::Ods => {
            office::convert(src, from, to, ctl, dir, stem)
        }
        Format::Pdf => pdf_in::convert(src, to, opts, ctl, dir, stem),
        Format::Svg => {
            let tree = svg::load(src)?;
            ctl.check()?;
            (ctl.progress)(0.3);
            let bytes = if to == Format::Pdf {
                svg::to_pdf(&tree)?
            } else {
                let img = svg::render(&tree)?;
                encode_raster(&img, to, opts, None, ctl, 0.4)?
            };
            finish_single(dir, stem, to, &bytes, ctl)
        }
        Format::Tiff => tiff_pages::convert(src, to, opts, ctl, dir, stem),
        Format::Gif if to == Format::Webp => {
            let data = std::fs::read(src).map_err(|e| ConvertError::from_read(&e))?;
            let moving = motion::gif(&data).filter(|g| g.frames > 1);
            let mut notes = vec![];
            if let Some(gif) = moving {
                if webp_anim::fits(&gif) {
                    let (bytes, whole) = webp_anim::from_gif(&data, &gif, opts.webp_quality, ctl)?;
                    if !whole {
                        notes.push("damaged");
                    }
                    let out = finish_single(dir, stem, to, &bytes, ctl)?;
                    return Ok(Output { notes, ..out });
                }
                notes.push("animation");
            }
            let first = raster::Loaded::plain(raster::decode_bytes(&data)?);
            single(&first, to, opts, ctl, dir, stem, notes)
        }
        _ => {
            let src_img = raster::load(src, from, opts.keep_metadata)?;
            // Hedefler hareket taşımaz (hareketli WebP yalnız GIF'ten yapılır).
            let notes = if src_img.animated {
                vec!["animation"]
            } else {
                vec![]
            };
            single(&src_img, to, opts, ctl, dir, stem, notes)
        }
    }
}

/// Tek resimden tek dosya.
fn single(
    img: &raster::Loaded,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &std::ffi::OsStr,
    notes: Vec<&'static str>,
) -> Result<Output, ConvertError> {
    ctl.check()?;
    (ctl.progress)(0.4);
    let bytes = if to == Format::Pdf {
        pdf_out::from_raster(img)?
    } else {
        encode_raster(&img.image, to, opts, img.exif.as_deref(), ctl, 0.4)?
    };
    let out = finish_single(dir, stem, to, &bytes, ctl)?;
    Ok(Output { notes, ..out })
}

/// Resmi kodlar. Kodlama tek ve sessiz bir çağrıdır, büyük resimde (özellikle AVIF ve GIF) dakikalar
/// sürebilir: sürdükçe işin çalıştığı bildirilir. Girdi çözülmüş pikseldir, dosya değil. Süre tavanı
/// boyuta bağlıdır; ölçülen en yavaş içerikte (saf gürültü) megapiksel başına 2 işlemci-saniye gerekir,
/// tavan iki çekirdekli yavaş bir bilgisayara da yetecek kadar yüksektir. `at`: o andaki ilerleme.
fn encode_raster(
    img: &image::DynamicImage,
    to: Format,
    opts: &Options,
    exif: Option<&[u8]>,
    ctl: &Control<'_>,
    at: f32,
) -> Result<Vec<u8>, ConvertError> {
    let megapixels = u64::from(img.width()) * u64::from(img.height()) / 1_000_000;
    ctl.keep_alive(at, Duration::from_secs(120 + 20 * megapixels), || {
        raster::encode(img, to, opts, exif)
    })
}

fn finish_single(
    dir: &Path,
    stem: &std::ffi::OsStr,
    to: Format,
    bytes: &[u8],
    ctl: &Control<'_>,
) -> Result<Output, ConvertError> {
    ctl.check()?;
    (ctl.progress)(0.9);
    let path = write::commit_file(dir, stem, to, bytes)?;
    (ctl.progress)(1.0);
    Ok(Output {
        files: vec![path],
        dir: None,
        notes: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Uzun çağrı sürerken ilerleme aynı değerle yinelenir; tavandan sonra susar (gerçekten donmuş
    /// iş yakalanabilsin); çağrı panik ederse bildirim iş parçacığı da biter.
    #[test]
    fn keep_alive_reports_until_done_or_the_limit() {
        let cancel = AtomicBool::new(false);
        let count = AtomicUsize::new(0);
        let progress = |p: f32| {
            assert_eq!(p, 0.4);
            count.fetch_add(1, Ordering::Relaxed);
        };
        let ctl = Control::new(&cancel, &progress);
        let nap = |ms| move || std::thread::sleep(Duration::from_millis(ms));
        ctl.keep_alive(0.4, Duration::from_secs(60), nap(1800));
        let long = count.swap(0, Ordering::Relaxed);
        assert!((2..=3).contains(&long), "{long}");
        ctl.keep_alive(0.4, Duration::from_millis(700), nap(2600));
        let capped = count.swap(0, Ordering::Relaxed);
        assert!((1..=2).contains(&capped), "{capped}");
        assert_eq!(ctl.keep_alive(0.4, Duration::from_secs(60), || 7), 7);
        let started = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ctl.keep_alive(0.4, Duration::from_secs(60), || panic!("deneme"))
        }));
        assert!(r.is_err() && started.elapsed() < Duration::from_secs(5));
    }
}
