//! SVG okuma, bitmap'e çizme ve vektör olarak PDF'e çevirme.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use image::{DynamicImage, RgbaImage};
use resvg::{tiny_skia, usvg};

use crate::ConvertError;

/// Küçük simgeler bu boyutun altındaysa uzun kenarı bu boyuta büyütülerek çizilir; SVG
/// vektör olduğundan büyütme kalite kaybettirmez.
const MIN_LONG_SIDE: f32 = 1024.0;
const MAX_LONG_SIDE: f32 = 8192.0;

fn fontdb() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    })
    .clone()
}

pub(crate) fn load(path: &Path) -> Result<usvg::Tree, ConvertError> {
    let data = std::fs::read(path).map_err(|e| ConvertError::from_read(&e))?;
    parse(&data)
}

pub(crate) fn parse(data: &[u8]) -> Result<usvg::Tree, ConvertError> {
    let opts = usvg::Options {
        // Dış dosyalara başvuran `<image href="...">` öğeleri çözülmez: dönüştürülen bir SVG
        // diskteki başka dosyaları okutamaz. Gömülü (data:) resimler çalışır.
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        fontdb: fontdb(),
        ..Default::default()
    };
    usvg::Tree::from_data(data, &opts).map_err(|_| ConvertError::Decode)
}

pub(crate) fn render(tree: &usvg::Tree) -> Result<DynamicImage, ConvertError> {
    let size = tree.size();
    let long = size.width().max(size.height());
    let scale = if long < MIN_LONG_SIDE {
        MIN_LONG_SIDE / long
    } else if long > MAX_LONG_SIDE {
        MAX_LONG_SIDE / long
    } else {
        1.0
    };
    draw(tree, scale)
}

/// Verilen boya sığan en büyük hâliyle çizer.
pub(crate) fn render_within(
    tree: &usvg::Tree,
    (w, h): (u32, u32),
) -> Result<DynamicImage, ConvertError> {
    let size = tree.size();
    draw(
        tree,
        (w as f32 / size.width()).min(h as f32 / size.height()),
    )
}

fn draw(tree: &usvg::Tree, scale: f32) -> Result<DynamicImage, ConvertError> {
    let size = tree.size();
    let w = (size.width() * scale).round().max(1.0) as u32;
    let h = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or(ConvertError::TooLarge)?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for p in pixmap.pixels() {
        let c = p.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    let img = RgbaImage::from_raw(w, h, rgba).ok_or(ConvertError::Encode)?;
    Ok(DynamicImage::ImageRgba8(img))
}

pub(crate) fn to_pdf(tree: &usvg::Tree) -> Result<Vec<u8>, ConvertError> {
    svg2pdf::to_pdf(
        tree,
        svg2pdf::ConversionOptions::default(),
        svg2pdf::PageOptions::default(),
    )
    .map_err(|_| ConvertError::Encode)
}
