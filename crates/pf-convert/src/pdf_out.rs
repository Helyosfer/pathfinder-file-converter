//! Bitmap resimden PDF: tek sayfa ([`from_raster`]) ya da sayfa sayfa yazılan belge ([`PdfPages`]).

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder};
use miniz_oxide::deflate::compress_to_vec_zlib;
use pdf_writer::{Chunk, Content, Filter, Finish, Name, Pdf, Rect, Ref};

use crate::raster::{flatten_on_white, Loaded};
use crate::write::StreamFile;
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

/// Yazılabilecek en büyük belge (`pdf_pages` ile aynı).
const MAX_OUTPUT: u64 = 4_000_000_000;
/// PDF okuyucularının kabul ettiği sayfa kenarı (punto).
const PAGE_SIDE: std::ops::RangeInclusive<f32> = 3.0..=14_400.0;

/// Çok sayfalı PDF. Her sayfa hazır olunca dosyaya yazılır ve bellekten çıkar; bırakılırsa geride
/// dosya kalmaz.
pub(crate) struct PdfPages {
    out: StreamFile,
    /// Yazılan bayt.
    len: u64,
    /// `n` numaralı nesnenin dosyadaki yeri: `offsets[n - 1]`. İlk ikisi katalog ve sayfa listesi.
    offsets: Vec<u64>,
    pages: Vec<Ref>,
}

impl PdfPages {
    pub(crate) fn create(dir: &Path) -> Result<Self, ConvertError> {
        let mut p = PdfPages {
            out: StreamFile::create(dir)?,
            len: 0,
            offsets: vec![0; 2],
            pages: Vec::new(),
        };
        p.write(b"%PDF-1.7\n%\x80\x80\x80\x80\n\n")?;
        Ok(p)
    }

    /// Sıradaki sayfa. `dpi` varsa kâğıt resmin gerçek boyudur, yoksa tek sayfadaki gibi 96 dpi.
    /// `photo`: kaynak zaten kayıplı, JPEG olarak gömülür.
    pub(crate) fn add(
        &mut self,
        img: &DynamicImage,
        dpi: Option<(f32, f32)>,
        photo: bool,
    ) -> Result<(), ConvertError> {
        let (w, h) = (img.width(), img.height());
        let (Ok(wi), Ok(hi)) = (i32::try_from(w), i32::try_from(h)) else {
            return Err(ConvertError::TooLarge);
        };
        let (pw, ph) = dpi
            .map(|(x, y)| (w as f32 * 72.0 / x, h as f32 * 72.0 / y))
            .filter(|(w, h)| PAGE_SIDE.contains(w) && PAGE_SIDE.contains(h))
            .unwrap_or((w as f32 * PT_PER_PX, h as f32 * PT_PER_PX));
        let alpha = alpha_channel(img);
        let picture = if photo && alpha.is_none() {
            let gray = !img.color().has_color();
            Picture {
                data: photo_jpeg(img, gray)?,
                filter: Filter::DctDecode,
                gray,
                bits: 8,
            }
        } else {
            lossless(img)
        };

        let mut c = Chunk::with_capacity(picture.data.len() + 1024);
        let mask_id = alpha.map(|a| {
            let id = self.next(&c);
            let data = compress_to_vec_zlib(&a, 6);
            let mut m = c.image_xobject(id, &data);
            m.filter(Filter::FlateDecode);
            m.width(wi).height(hi);
            m.color_space().device_gray();
            m.bits_per_component(8);
            id
        });
        let image_id = self.next(&c);
        let mut x = c.image_xobject(image_id, &picture.data);
        x.filter(picture.filter);
        x.width(wi).height(hi);
        if picture.gray {
            x.color_space().device_gray();
        } else {
            x.color_space().device_rgb();
        }
        x.bits_per_component(picture.bits);
        if let Some(id) = mask_id {
            x.s_mask(id);
        }
        x.finish();

        let name = Name(b"Im0");
        let mut content = Content::new();
        content.save_state();
        content.transform([pw, 0.0, 0.0, ph, 0.0, 0.0]);
        content.x_object(name);
        content.restore_state();
        let content_id = self.next(&c);
        c.stream(content_id, &content.finish());

        let page_id = self.next(&c);
        let mut page = c.page(page_id);
        page.media_box(Rect::new(0.0, 0.0, pw, ph));
        page.parent(Ref::new(2));
        page.contents(content_id);
        page.resources().x_objects().pair(name, image_id);
        page.finish();
        self.pages.push(page_id);
        self.write(c.as_bytes())
    }

    pub(crate) fn finish(mut self, dir: &Path, stem: &OsStr) -> Result<PathBuf, ConvertError> {
        let mut c = Chunk::new();
        self.offsets[0] = self.len;
        c.indirect(Ref::new(1))
            .dict()
            .pair(Name(b"Type"), Name(b"Catalog"))
            .pair(Name(b"Pages"), Ref::new(2));
        self.offsets[1] = self.len + c.len() as u64;
        c.pages(Ref::new(2))
            .count(self.pages.len() as i32)
            .kids(self.pages.iter().copied());
        self.write(c.as_bytes())?;

        let size = self.offsets.len() + 1;
        let mut end = format!("xref\n0 {size}\n0000000000 65535 f\r\n");
        for at in &self.offsets {
            end.push_str(&format!("{at:010} 00000 n\r\n"));
        }
        end.push_str(&format!(
            "trailer\n<<\n  /Size {size}\n  /Root 1 0 R\n>>\nstartxref\n{}\n%%EOF",
            self.len
        ));
        self.write(end.as_bytes())?;
        self.out.commit(dir, stem, pf_core::Format::Pdf)
    }

    /// `c`'ye yazılacak sonraki nesnenin numarası.
    fn next(&mut self, c: &Chunk) -> Ref {
        self.offsets.push(self.len + c.len() as u64);
        Ref::new(self.offsets.len() as i32)
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), ConvertError> {
        self.len += bytes.len() as u64;
        if self.len > MAX_OUTPUT {
            return Err(ConvertError::TooLarge);
        }
        self.out
            .write_all(bytes)
            .map_err(|e| ConvertError::from_write(&e))
    }
}

struct Picture {
    data: Vec<u8>,
    filter: Filter,
    gray: bool,
    bits: i32,
}

/// Kayıpsız gömülen sayfa resmi: siyah beyaz (faks) 1 bit, gri 8 bit, ötekiler RGB.
fn lossless(img: &DynamicImage) -> Picture {
    let gray = !img.color().has_color();
    let (raw, bits) = if !gray {
        (flatten_on_white(img).into_raw(), 8)
    } else {
        let l = if img.color().has_alpha() {
            DynamicImage::ImageRgb8(flatten_on_white(img)).to_luma8()
        } else {
            img.to_luma8()
        };
        if l.as_raw().iter().all(|&p| p == 0 || p == 255) {
            let rows = l.as_raw().chunks_exact(l.width() as usize);
            let packed = rows.flat_map(|row| {
                row.chunks(8)
                    .map(|px| (0..8).fold(0, |b, i| b << 1 | (px.get(i).copied().unwrap_or(0) & 1)))
            });
            (packed.collect(), 1)
        } else {
            (l.into_raw(), 8)
        }
    };
    Picture {
        data: compress_to_vec_zlib(&raw, 6),
        filter: Filter::FlateDecode,
        gray,
        bits,
    }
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
