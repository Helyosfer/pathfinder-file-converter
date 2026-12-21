//! Bitmap resimden tek sayfalık PDF.

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder};
use miniz_oxide::deflate::compress_to_vec_zlib;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};

use crate::raster::{flatten_on_white, Loaded};
use crate::ConvertError;

/// Pikselden puntoya: resim 96 dpi kabul edilir (ekranda göründüğü boyut).
const PT_PER_PX: f32 = 0.75;

/// Yeniden kodlanan fotoğrafın PDF'teki JPEG kalitesi. Kaynak zaten kayıplı olduğundan
/// kayıpsız gömmek kaliteyi artırmıyor, dosyayı 4–5 kat büyütüyordu (12 MP telefon
/// fotoğrafı: 4,5 MB → 23,8 MB). JPEG çıktısının kalitesinden (88) yüksek tutulur.
const PHOTO_QUALITY: u8 = 92;

pub(crate) fn from_raster(src: &Loaded) -> Result<Vec<u8>, ConvertError> {
    let img = &src.image;
    let (w, h) = (img.width(), img.height());
    let (wi, hi) = (i32::try_from(w), i32::try_from(h));
    let (Ok(wi), Ok(hi)) = (wi, hi) else {
        return Err(ConvertError::TooLarge);
    };

    let catalog_id = Ref::new(1);
    let pages_id = Ref::new(2);
    let page_id = Ref::new(3);
    let image_id = Ref::new(4);
    let mask_id = Ref::new(5);
    let content_id = Ref::new(6);
    let image_name = Name(b"Im0");

    let mut pdf = Pdf::new();
    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id).kids([page_id]).count(1);

    let (pw, ph) = (w as f32 * PT_PER_PX, h as f32 * PT_PER_PX);
    let mut page = pdf.page(page_id);
    page.media_box(Rect::new(0.0, 0.0, pw, ph));
    page.parent(pages_id);
    page.contents(content_id);
    page.resources().x_objects().pair(image_name, image_id);
    page.finish();

    let alpha = alpha_channel(img);

    // JPEG kaynak yeniden kodlanmadan gömülür (yalnızca görüntü verisi, metadata'sız): kalite
    // kaybı olmaz, dosya büyümez. Döndürülmesi ya da rengi çevrilmesi gereken fotoğraf JPEG
    // olarak yeniden kodlanır; kayıpsız kaynaklar (PNG …) kayıpsız kalır.
    let (data, filter, gray) = match &src.jpeg {
        Some(j) if alpha.is_none() => (j.bytes.clone(), Filter::DctDecode, j.gray),
        _ if alpha.is_none() && src.photo => {
            let gray = matches!(img.color(), image::ColorType::L8 | image::ColorType::L16);
            let mut jpeg = photo_jpeg(img, gray)?;
            if let Some(e) = &src.exif {
                jpeg = crate::metadata::attach(jpeg, pf_core::Format::Jpeg, e);
            }
            (jpeg, Filter::DctDecode, gray)
        }
        _ => {
            let rgb = flatten_on_white(img);
            (
                compress_to_vec_zlib(rgb.as_raw(), 6),
                Filter::FlateDecode,
                false,
            )
        }
    };
    let mut x = pdf.image_xobject(image_id, &data);
    x.filter(filter);
    x.width(wi);
    x.height(hi);
    if gray {
        x.color_space().device_gray();
    } else {
        x.color_space().device_rgb();
    }
    x.bits_per_component(8);
    if alpha.is_some() {
        x.s_mask(mask_id);
    }
    x.finish();

    if let Some(a) = alpha {
        let data = compress_to_vec_zlib(&a, 6);
        let mut m = pdf.image_xobject(mask_id, &data);
        m.filter(Filter::FlateDecode);
        m.width(wi);
        m.height(hi);
        m.color_space().device_gray();
        m.bits_per_component(8);
        m.finish();
    }

    let mut content = Content::new();
    content.save_state();
    content.transform([pw, 0.0, 0.0, ph, 0.0, 0.0]);
    content.x_object(image_name);
    content.restore_state();
    pdf.stream(content_id, &content.finish());

    Ok(pdf.finish())
}

/// Opak fotoğrafı PDF'e gömülecek JPEG'e kodlar (metadata yazılmaz).
fn photo_jpeg(img: &DynamicImage, gray: bool) -> Result<Vec<u8>, ConvertError> {
    let mut out = Vec::new();
    let enc = JpegEncoder::new_with_quality(&mut out, PHOTO_QUALITY);
    let r = if gray {
        let l = img.to_luma8();
        enc.write_image(l.as_raw(), l.width(), l.height(), ExtendedColorType::L8)
    } else {
        let rgb = flatten_on_white(img);
        enc.write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
    };
    r.map_err(|_| ConvertError::Encode)?;
    Ok(out)
}

/// Resimde gerçekten saydam piksel varsa alfa kanalı; tamamen opaksa `None`.
fn alpha_channel(img: &DynamicImage) -> Option<Vec<u8>> {
    if !img.color().has_alpha() {
        return None;
    }
    let rgba = img.to_rgba8();
    let alpha: Vec<u8> = rgba.pixels().map(|p| p[3]).collect();
    alpha.iter().any(|&a| a < 255).then_some(alpha)
}
