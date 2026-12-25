//! PDF sayfalarını resme çevirme.

use std::ffi::OsStr;
use std::path::Path;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};
use image::{DynamicImage, RgbaImage};
use pf_core::Format;

use crate::write::{commit_file, PagesDir};
use crate::{raster, Control, ConvertError, Options, Output};

/// Çizim yüzeyinin kenar sınırı (çizici 16 bit boyut kullanır); çok büyük sayfalar bu sınıra
/// sığacak kadar küçültülür.
const MAX_SIDE: f32 = 8000.0;

pub(crate) fn convert(
    src: &Path,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<Output, ConvertError> {
    let data = std::fs::read(src).map_err(|e| ConvertError::from_read(&e))?;
    let pdf = Pdf::new(data).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => ConvertError::Encrypted,
        _ => ConvertError::Decode,
    })?;
    let pages = pdf.pages();
    let total = pages.len();
    if total == 0 {
        return Err(ConvertError::Decode);
    }

    let cache = RenderCache::new();
    let interp = InterpreterSettings::default();
    let settings = RenderSettings::default();
    let render_page = |i: usize| -> Result<Vec<u8>, ConvertError> {
        let page = &pages[i];
        let (w, h) = page.render_dimensions();
        let scale = opts.pdf_scale.min(MAX_SIDE / w.max(h).max(1.0)).max(0.01);
        let pixmap = render(
            page,
            &cache,
            &interp,
            &settings,
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        let (pw, ph) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
        if pw == 0 || ph == 0 {
            return Err(ConvertError::Decode);
        }
        let rgba = RgbaImage::from_raw(pw, ph, pixmap.take_rgba8(ImageAlphaType::Alpha))
            .ok_or(ConvertError::Decode)?;
        // Zemin beyaz olduğundan sayfa opaktır; RGB'ye inmek dosyaları küçültür.
        let img = DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(rgba).to_rgb8());
        raster::encode(&img, to, opts, None)
    };

    let step = |done: usize| 0.05 + 0.9 * (done as f32 / total as f32);

    if total == 1 {
        let bytes = render_page(0)?;
        ctl.check()?;
        let path = commit_file(dir, stem, to, &bytes)?;
        (ctl.progress)(1.0);
        return Ok(Output {
            files: vec![path],
            dir: None,
            notes: vec![],
        });
    }

    let mut out = PagesDir::create(dir, stem, total, to)?;
    (ctl.dir_created)(out.path());
    for i in 0..total {
        ctl.check()?;
        let bytes = render_page(i)?;
        out.add(i + 1, &bytes)?;
        (ctl.progress)(step(i + 1));
    }
    ctl.check()?;
    let (dir, files) = out.finish();
    (ctl.progress)(1.0);
    Ok(Output {
        files,
        dir: Some(dir),
        notes: vec![],
    })
}
