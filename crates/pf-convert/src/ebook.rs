//! Belge → EPUB ve e-kitap ayarları. Kitabı `pf-office` yazar; burada belge okunur, seçilen kapak
//! resmi açılıp küçültülür ve ayar penceresinin ilk hâli hazırlanır.

use std::ffi::OsStr;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, Limits};
use pf_core::{detect, is_supported, Format, Kind};
use pf_office::{ChapterLayout, EbookPreview};
use serde::{Deserialize, Serialize};

use crate::{finish_single, office, raster, svg, Control, ConvertError, Options, Output};

/// Kapağın kitaptaki en büyük boyu.
const COVER: (u32, u32) = (1600, 2560);
/// Penceredeki önizlemesininki.
const SMALL: (u32, u32) = (320, 512);

/// Kişinin e-kitap için seçtikleri. Boş bırakılanı belge belirler.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EbookOptions {
    pub title: Option<String>,
    pub author: Option<String>,
    pub language: Option<String>,
    /// Kapak resminin dosyası: okunabilen her resim biçimi.
    pub cover: Option<PathBuf>,
    pub chapters: ChapterLayout,
}

/// Seçilen kapağın önizlemesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EbookCover {
    /// Resmin kendi boyu.
    pub width: u32,
    pub height: u32,
    /// Küçük JPEG.
    pub image: Vec<u8>,
}

pub(crate) fn convert(
    src: &Path,
    from: Format,
    chosen: Option<&EbookOptions>,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<Output, ConvertError> {
    let doc = document(src, from)?;
    ctl.check()?;
    (ctl.progress)(0.1);
    let options = match chosen {
        Some(o) => pf_office::EbookOptions {
            title: o.title.clone(),
            author: o.author.clone(),
            language: o.language.clone(),
            cover: o.cover.as_deref().map(cover).transpose()?,
            chapters: o.chapters,
        },
        None => pf_office::EbookOptions::default(),
    };
    ctl.check()?;
    let made = ctl.keep_alive(0.4, Duration::from_secs(300), || {
        pf_office::docx_to_epub(&doc.data, &stem.to_string_lossy(), &options)
            .map_err(office::office_error)
    })?;
    let mut out = finish_single(dir, stem, Format::Epub, &made.epub, ctl)?;
    let mut lost = doc.warnings;
    lost.extend(made.warnings);
    lost.sort();
    lost.dedup();
    out.notes = lost.into_iter().map(|w| w.code()).collect();
    Ok(out)
}

/// Belge, `pf-office`in e-kitap yazarken okuduğu biçimde (DOCX). ODT burada bellekte DOCX'e çevrilir;
/// önizleme ve dönüşüm ikisi de buradan geçer.
fn document(src: &Path, from: Format) -> Result<pf_office::Docx, ConvertError> {
    let data = office::read(src)?;
    match from {
        Format::Docx => Ok(pf_office::Docx {
            data,
            warnings: vec![],
        }),
        Format::Odt => pf_office::odt_to_docx(&data).map_err(office::office_error),
        _ => Err(ConvertError::Unsupported),
    }
}

/// Ayar penceresinin ilk hâli: belgeden önerilen ad, yazar, dil, kapak ve her bölme biçiminde
/// bulunan bölümler. Belgenin kendi kapağı küçük JPEG olarak gelir.
pub fn ebook_preview(src: &Path) -> Result<EbookPreview, ConvertError> {
    guarded(|| {
        let from = detect(src)?.format;
        if !is_supported(from, Format::Epub) {
            return Err(ConvertError::Unsupported);
        }
        let data = document(src, from)?.data;
        let name = src.file_stem().unwrap_or_default().to_string_lossy();
        let mut p = pf_office::docx_ebook_preview(&data, &name).map_err(office::office_error)?;
        p.cover = p.cover.and_then(|b| small(&open(&b)?).ok());
        Ok(p)
    })
}

/// Seçilen kapağın önizlemesi; açılamayan resim burada, kitap yapılmadan anlaşılır.
pub fn ebook_cover(path: &Path) -> Result<EbookCover, ConvertError> {
    guarded(|| {
        let img = picture(path)?.image;
        Ok(EbookCover {
            width: img.width(),
            height: img.height(),
            image: small(&img)?,
        })
    })
    .map_err(|_| ConvertError::Cover)
}

/// Çözücülerin paniği uygulamayı düşürmez ([`crate::convert`] gibi).
fn guarded<T>(work: impl FnOnce() -> Result<T, ConvertError>) -> Result<T, ConvertError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or(Err(ConvertError::Decode))
}

/// Kitaba girecek kapak: [`COVER`] içine sığan JPEG. Kırpılmaz ve büyütülmez; zaten sığan JPEG
/// yeniden kodlanmaz. Konum ve cihaz bilgileri her durumda atılır.
fn cover(path: &Path) -> Result<Vec<u8>, ConvertError> {
    let made = guarded(|| {
        let p = picture(path)?;
        let fits = p.image.width() <= COVER.0 && p.image.height() <= COVER.1;
        match p.jpeg {
            Some(j) if fits => Ok(j.bytes),
            _ => jpeg(&fit(&p.image, COVER)),
        }
    });
    made.map_err(|_| ConvertError::Cover)
}

fn picture(path: &Path) -> Result<raster::Loaded, ConvertError> {
    let from = detect(path)?.format;
    match from {
        Format::Svg => Ok(raster::Loaded::plain(svg::render_within(
            &svg::load(path)?,
            COVER,
        )?)),
        f if f.kind() == Kind::Image => raster::load(path, from, false),
        _ => Err(ConvertError::Unsupported),
    }
}

/// Belgenin içinden çıkan resim. `pf-office` onu daha önce açıp denetlemiştir.
fn open(bytes: &[u8]) -> Option<DynamicImage> {
    if let Ok(tree) = svg::parse(bytes) {
        return svg::render(&tree).ok();
    }
    let mut r = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(raster::MAX_ALLOC);
    r.limits(limits);
    r.decode().ok()
}

fn small(img: &DynamicImage) -> Result<Vec<u8>, ConvertError> {
    jpeg(&fit(img, SMALL))
}

/// Oranını koruyarak küçültür.
fn fit(img: &DynamicImage, (w, h): (u32, u32)) -> DynamicImage {
    if img.width() <= w && img.height() <= h {
        img.clone()
    } else {
        img.resize(w, h, FilterType::Lanczos3)
    }
}

fn jpeg(img: &DynamicImage) -> Result<Vec<u8>, ConvertError> {
    raster::encode(img, Format::Jpeg, &Options::default(), None)
}
