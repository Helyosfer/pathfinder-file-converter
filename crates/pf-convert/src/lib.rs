//! Dönüştürme motoru. Kaynak dosyayı okur, istenen biçime çevirir ve sonucu kaynağın yanına
//! (ya da `Options::out_dir` klasörüne) yazar. Kaynak hiçbir durumda değiştirilmez; yarım kalan iş arkasında dosya bırakmaz.

mod audio;
mod avif;
mod color;
mod compress;
mod error;
mod heic;
mod isobmff;
pub mod journal;
mod jxl;
mod pdf_in;
mod pdf_out;
mod raster;
mod svg;
mod tonemap;
mod video;
pub use video::gpu::{probe_bundled_gpu, probe_gpu, Gpu, GpuApi, HwVideo};
pub use video::thumbnail;
mod metadata;
mod write;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use pf_core::{detect, is_supported, Format};

pub use compress::{compress, compress_with, CompressOutput, Method};
pub use error::ConvertError;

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
    /// Fotoğraf ve videoların konum, cihaz ve tarih bilgileri (EXIF, video kapsayıcısının
    /// genel etiketleri) çıktıya taşınsın mı. Varsayılan `false`: hepsi atılır. Uygulamada
    /// yalnızca gelişmiş modda açılabilir.
    pub keep_metadata: bool,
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
        }
    }
}

/// İptal bayrağı ve bildirimler.
pub struct Control<'a> {
    pub cancel: &'a AtomicBool,
    /// İlerleme, 0.0–1.0.
    pub progress: &'a (dyn Fn(f32) + Sync),
    /// İşçi, GPU kilidini aldığında ana sürece haber verir.
    pub gpu_started: &'a (dyn Fn() + Sync),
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
            dir_created: &|_| {},
        }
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
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        convert_inner(src, to, opts, ctl, (hw, gpu))
    }))
    .unwrap_or(Err(ConvertError::Decode))
}

fn convert_inner(
    src: &Path,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
    hw: (HwVideo, Option<&Gpu>),
) -> Result<Output, ConvertError> {
    let from = detect(src)?.format;
    if !is_supported(from, to) {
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
        _ if from.kind() == pf_core::Kind::Video || to == Format::M4a => {
            video::convert(src, from, to, ctl, dir, stem, hw, opts.keep_metadata)
        }
        _ if from.kind() == pf_core::Kind::Audio => audio::convert(src, to, ctl, dir, stem),
        Format::Pdf => pdf_in::convert(src, to, opts, ctl, dir, stem),
        Format::Svg => {
            let tree = svg::load(src)?;
            ctl.check()?;
            (ctl.progress)(0.3);
            let bytes = if to == Format::Pdf {
                svg::to_pdf(&tree)?
            } else {
                raster::encode(&svg::render(&tree)?, to, opts, None)?
            };
            finish_single(dir, stem, to, &bytes, ctl)
        }
        _ => {
            let src_img = raster::load(src, from, opts.keep_metadata)?;
            ctl.check()?;
            (ctl.progress)(0.4);
            let bytes = if to == Format::Pdf {
                pdf_out::from_raster(&src_img)?
            } else {
                raster::encode(&src_img.image, to, opts, src_img.exif.as_deref())?
            };
            finish_single(dir, stem, to, &bytes, ctl)
        }
    }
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
    })
}
