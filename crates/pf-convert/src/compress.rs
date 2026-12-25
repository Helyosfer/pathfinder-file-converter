//! Resmi bir boyut sınırına sığdırma ("en çok 2 MB").
//!
//! Kişi bir yere yükleyeceği resmi (e-Devlet, iş başvurusu, e-posta) sınırın altına indirmek
//! ister. Biçim varsayılan olarak aynı kalır (yükleme siteleri çoğunlukla yalnızca JPG/PNG
//! kabul eder); biçim yalnızca `to` ile değişir, kendiliğinden değişmez.
//!
//! Sıra:
//! 1. Kayıpsız: PNG yeniden paketlenir (oxipng). JPEG için saf Rust bir kayıpsız iyileştirici
//!    yok; bu adım JPEG'de atlanır.
//! 2. Kayıplı: PNG'de renk sayısı 256'ya indirilir (quantette, yarı saydamlıkta exoquant);
//!    JPEG/WebP/AVIF'te sınıra sığan en yüksek kalite aranır.
//! 3. Son çare: çözünürlük adım adım küçültülür; en kısa kenar 320 pikselin altına inmez.
//!
//! Kayıplı sonuç algısal ölçüyle (SSIMULACRA2) denetlenir: puan [`search::MIN_SCORE`] altına
//! düşecekse kalite düşürmek yerine çözünürlük küçültülür. Ayrıntılar `compress/search.rs`'te.
//!
//! Hareketli GIF hareketli GIF olarak küçülür (`video/gif_shrink.rs`): daha az renk, kare ve piksel. Hareketi
//! korunamayan öteki resimlerde ve çok sayfalı TIFF'te iş durur; geriye tek kare ya da tek sayfa kalmaz.
//!
//! PDF kaynakta (taranmış belgeler) yalnızca sayfa resimleri yeniden sıkıştırılır; metin katmanı,
//! vektörler, yer imleri, bağlantılar ve form alanları dokunulmadan kalır (`compress/pdf.rs`).

mod codec;
mod metric;
pub(crate) mod pdf;
mod search;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use image::DynamicImage;
use pf_core::{detect, Format};

use crate::video::gif_shrink;
use crate::{motion, raster, tiff_pages, write, Control, ConvertError};

/// Küçültmenin hangi yolla sınıra sığdığı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// Pikseller aynı; yalnızca daha iyi paketlendi.
    Lossless,
    /// Aynı çözünürlükte kayıplı (düşük kalite ya da az renk).
    Lossy,
    /// Çözünürlük küçültüldü.
    Resized,
    /// Hareketli GIF: karelerin bir bölümü atıldı.
    Frames,
    /// Hareketli GIF: hem kareler azaldı hem çözünürlük küçüldü.
    #[serde(rename = "framesResized")]
    FramesResized,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressOutput {
    pub file: PathBuf,
    /// Kaynağın bayt cinsinden boyutu.
    pub before: u64,
    /// Sonucun bayt cinsinden boyutu.
    pub after: u64,
    pub method: Method,
}

/// Küçültmenin yazabildiği biçimler.
const OUTPUTS: [Format; 4] = [Format::Png, Format::Jpeg, Format::Webp, Format::Avif];

/// `src` resmini en çok `max_bytes` bayta sığdırıp `out_dir`'e (yoksa kaynağın yanına) yazar.
///
/// - `to` yoksa kaynağın biçimi korunur (hareketsiz GIF JPG olur); kaynak zaten sınırın altındaysa
///   `AlreadySmall`.
/// - Aynı biçimde sonuç kaynaktan büyük olamaz.
/// - `budget` arama süresidir; dolunca o ana kadar sınıra sığan en iyi sonuç yazılır.
/// - Hiçbir yol sığmazsa `CannotReach`.
///
/// Çözücülerden birinin panik etmesi uygulamayı düşürmez: `convert` gibi "bozuk dosya"
/// hatasına çevrilir.
pub fn compress(
    src: &Path,
    to: Option<Format>,
    max_bytes: u64,
    out_dir: Option<&Path>,
    budget: Duration,
    ctl: &Control<'_>,
) -> Result<CompressOutput, ConvertError> {
    compress_with(src, to, max_bytes, out_dir, budget, false, ctl)
}

/// [`compress`]; `keep_metadata` ile kaynağın EXIF'i (konum, cihaz, tarih) ya da PDF'in belge
/// bilgileri, XMP'si ve gömülü JPEG'lerinin EXIF'i çıktıya taşınır ([`crate::Options::keep_metadata`]).
/// EXIF dahil sonuç yine `max_bytes`'ı aşmaz.
pub fn compress_with(
    src: &Path,
    to: Option<Format>,
    max_bytes: u64,
    out_dir: Option<&Path>,
    budget: Duration,
    keep_metadata: bool,
    ctl: &Control<'_>,
) -> Result<CompressOutput, ConvertError> {
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compress_inner(src, to, max_bytes, out_dir, budget, keep_metadata, ctl)
    }))
    .unwrap_or(Err(ConvertError::Decode))?;
    write::settle_permissions(src, std::slice::from_ref(&out.file), None);
    Ok(out)
}

fn compress_inner(
    src: &Path,
    to: Option<Format>,
    max_bytes: u64,
    out_dir: Option<&Path>,
    budget: Duration,
    keep_metadata: bool,
    ctl: &Control<'_>,
) -> Result<CompressOutput, ConvertError> {
    let start = Instant::now();
    let from = detect(src)?.format;
    let asked = to.is_some();
    // Biçim istenmemişse kaynağınki kalır; o yazılamıyorsa (HEIC, TIFF …) JPG.
    let kept = matches!(from, Format::Pdf | Format::Gif) || OUTPUTS.contains(&from);
    let mut to = to.unwrap_or(if kept { from } else { Format::Jpeg });
    let same = to == from;
    if from == Format::Pdf {
        // PDF yalnızca PDF olarak küçültülür; sayfaları resme çevirmek `convert`'in işi.
        if to != Format::Pdf {
            return Err(ConvertError::Unsupported);
        }
    } else if !(OUTPUTS.contains(&to) && readable(from) || same && from == Format::Gif) {
        return Err(ConvertError::Unsupported);
    }
    let before = std::fs::metadata(src)
        .map_err(|e| ConvertError::from_read(&e))?
        .len();
    // İstenmeden JPG'ye çevirmek, sınırın altındaki dosyayı büyütebilirdi.
    if (same || !asked) && before <= max_bytes {
        return Err(ConvertError::AlreadySmall);
    }
    let dir = match out_dir {
        Some(d) => d,
        None => src.parent().ok_or(ConvertError::Write)?,
    };
    let stem = src.file_stem().ok_or(ConvertError::Write)?;
    ctl.check()?;
    (ctl.progress)(0.02);

    if from == Format::Pdf {
        let data = std::fs::read(src).map_err(|e| ConvertError::from_read(&e))?;
        let found = pdf::run_limited(pdf::Job {
            data,
            limit: max_bytes,
            keep_metadata,
            deadline: start + budget,
            ctl,
        })?;
        debug_assert!(found.bytes.len() as u64 <= max_bytes);
        ctl.check()?;
        let file = write::commit_file(dir, stem, Format::Pdf, &found.bytes)?;
        (ctl.progress)(1.0);
        return Ok(CompressOutput {
            file,
            before,
            after: found.bytes.len() as u64,
            method: found.method,
        });
    }

    if to == Format::Gif {
        let data = std::fs::read(src).map_err(|e| ConvertError::from_read(&e))?;
        let moving = motion::gif(&data).filter(|g| g.frames > 1);
        drop(data);
        if let Some(gif) = moving {
            let (tmp, method) = gif_shrink::run(src, &gif, max_bytes, start + budget, dir, ctl)?;
            let after = std::fs::metadata(tmp.path())
                .map_err(|e| ConvertError::from_write(&e))?
                .len();
            debug_assert!(after <= max_bytes);
            ctl.check()?;
            let file = tmp.commit(dir, stem, to)?;
            (ctl.progress)(1.0);
            return Ok(CompressOutput {
                file,
                before,
                after,
                method,
            });
        }
        // Hareketsiz GIF JPG olarak küçülür.
        to = Format::Jpeg;
    }

    let loaded = if from == Format::Tiff {
        let data = std::fs::read(src).map_err(|e| ConvertError::from_read(&e))?;
        raster::Loaded::plain(tiff_pages::only_page(data, ctl)?)
    } else {
        raster::load(src, from, keep_metadata)?
    };
    if loaded.animated {
        return Err(ConvertError::Animated);
    }
    let image = loaded.image;
    // EXIF yalnızca içine yazılabilen biçimlerde taşınır; sığmak için arama sınırından düşülür
    // (bölüm başlıkları için 64 bayt pay).
    let metadata = if to == Format::Jpeg {
        loaded.exif.and_then(crate::metadata::jpeg_exif)
    } else {
        loaded.exif
    };
    let exif = metadata
        .as_ref()
        .filter(|_| matches!(to, Format::Jpeg | Format::Png | Format::Webp));
    let reserve = exif.as_ref().map_or(0, |e| e.len() as u64 + 64);
    ctl.check()?;
    (ctl.progress)(0.1);

    // Aynı biçimde sonuç kaynaktan büyük olamaz; `before > max_bytes` olduğundan sınır
    // bunu zaten sağlar.
    let limit = max_bytes
        .checked_sub(reserve)
        .ok_or(ConvertError::CannotReach)?;
    let found = search::run(search::Job {
        image: prepare(image, to),
        avif_exif: metadata.as_deref(),
        to,
        limit,
        deadline: start + budget,
        start,
        ctl,
    })?;
    debug_assert!(found.bytes.len() as u64 <= limit);
    ctl.check()?;
    (ctl.progress)(0.97);

    let bytes = match exif {
        Some(e) => crate::metadata::attach(found.bytes, to, e),
        None => found.bytes,
    };
    debug_assert!(bytes.len() as u64 <= max_bytes);
    let file = write::commit_file(dir, stem, to, &bytes)?;
    (ctl.progress)(1.0);
    Ok(CompressOutput {
        file,
        before,
        after: bytes.len() as u64,
        method: found.method,
    })
}

/// `raster::load` ile okunabilen biçimler (SVG ve PDF çizilerek okunur; küçültmeye girmez).
fn readable(f: Format) -> bool {
    use Format::*;
    matches!(
        f,
        Png | Jpeg | Webp | Gif | Bmp | Tiff | Ico | Avif | Heic | Jxl
    )
}

/// Resmi kodlayıcıların beklediği biçime getirir:
/// - 16 bit yalnızca PNG'de kalır (kayıpsız adım için); diğerleri 8 bite iner.
/// - Hiç saydam pikseli olmayan resmin saydamlık kanalı atılır.
/// - JPEG saydamlık bilmez: saydam alanlar beyaz zemine oturtulur (`convert` gibi).
/// - Renkli görünen ama bütün pikselleri gri olan resim griye çevrilir (JPEG'de daha küçük).
fn prepare(img: DynamicImage, to: Format) -> DynamicImage {
    use DynamicImage::*;
    let sixteen = matches!(
        img,
        ImageLuma16(_) | ImageLumaA16(_) | ImageRgb16(_) | ImageRgba16(_)
    );
    let img = match img {
        ImageLuma8(_) | ImageLumaA8(_) | ImageRgb8(_) | ImageRgba8(_) => img,
        _ if sixteen && to == Format::Png => img,
        ImageLuma16(_) => ImageLuma8(img.to_luma8()),
        ImageLumaA16(_) => ImageLumaA8(img.to_luma_alpha8()),
        _ if img.color().has_alpha() => ImageRgba8(img.to_rgba8()),
        _ => ImageRgb8(img.to_rgb8()),
    };
    let img = if to == Format::Jpeg && img.color().has_alpha() {
        ImageRgb8(raster::flatten_on_white(&img))
    } else if img.color().has_alpha() && codec::alpha_kind(&img) == codec::Alpha::Opaque {
        drop_alpha(img)
    } else {
        img
    };
    match img {
        ImageRgb8(ref rgb) if codec::all_gray(rgb.as_raw(), 3) => ImageLuma8(img.to_luma8()),
        ImageRgba8(ref rgba) if codec::all_gray(rgba.as_raw(), 4) => {
            ImageLumaA8(img.to_luma_alpha8())
        }
        _ => img,
    }
}

fn drop_alpha(img: DynamicImage) -> DynamicImage {
    use DynamicImage::*;
    match img {
        ImageLumaA8(_) => ImageLuma8(img.to_luma8()),
        ImageLumaA16(_) => ImageLuma16(img.to_luma16()),
        ImageRgba16(_) => ImageRgb16(img.to_rgb16()),
        _ => ImageRgb8(img.to_rgb8()),
    }
}
