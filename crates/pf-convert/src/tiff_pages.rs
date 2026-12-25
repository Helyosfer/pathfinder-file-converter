//! Çok sayfalı TIFF (taranmış belge, faks): sayfaları bulma ve sırayla çevirme.
//!
//! `image` yalnız ilk sayfayı çözer. Sayfa zinciri (IFD'ler) burada okunur; bir sayfa, dosya
//! başlığındaki "ilk sayfa" adresi ona çevrilerek aynı çözücüyle açılır: renk, derinlik ve yön tek
//! sayfalık dosyadaki yoldan geçer. Sayfalar birer birer çözülüp yazılır, hepsi bellekte durmaz.
//! `image`'in tanımadığı türler (G3 faks, renk paletli, 2 ve 4 bit, saydamlığı olan gri) paketlenen
//! ffmpeg'le çözülür.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::Path;

use image::metadata::Orientation;
use image::DynamicImage;
use pf_core::Format;

use crate::pdf_out::PdfPages;
use crate::video::{self, args, Job, Reporter, Stdout};
use crate::write::PagesDir;
use crate::{raster, Control, ConvertError, Options, Output};

/// Zincirdeki en çok IFD ve bunlardaki en çok etiket: birkaç baytlık sayfalarla şişirilmiş dosyaya
/// karşı. Gerçek sayfada 10–50 etiket olur.
const MAX_PAGES: usize = 100_000;
const MAX_TAGS: usize = 5_000_000;

/// Akla yatkın çözünürlük aralığı (dpi); dışındaki değer yok sayılır.
const DPI: std::ops::RangeInclusive<f32> = 30.0..=4800.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Page {
    /// Sayfanın IFD'sinin ve onun sonundaki "sonraki IFD" adresinin dosyadaki yeri.
    at: u32,
    link: usize,
    /// Yatay ve dikey çözünürlük (inç başına piksel), yön uygulandıktan sonraki eksenlerde.
    dpi: Option<(f32, f32)>,
    /// Sayfa zaten kayıplı (JPEG) sıkıştırılmış.
    photo: bool,
    /// Yön etiketi (EXIF'teki gibi 1–8).
    turn: u8,
    /// `image`'in tanımadığı türde.
    odd: bool,
    second: Option<Second>,
}

/// Gri resmin ikinci örneği.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Second {
    Alpha,
    /// Saydamlık; 0'ın beyaz olduğu resimde ffmpeg onu da ters çevirir.
    Flipped,
    /// Saydamlık olduğu yazılmamış: gösterilmez.
    Unknown,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Pages {
    list: Vec<Page>,
    /// Zincir okunamayan bir yeri gösteriyor (kesik dosya): arkadaki sayfalar yok.
    cut: bool,
}

/// TIFF'in sayıları, dosyanın bayt sırasıyla ve sınır denetimiyle.
#[derive(Clone, Copy)]
struct Tiff<'a> {
    data: &'a [u8],
    big_endian: bool,
}

impl<'a> Tiff<'a> {
    fn open(data: &'a [u8]) -> Option<Self> {
        let big_endian = match data.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Tiff { data, big_endian })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b = *self.data.get(at..)?.first_chunk()?;
        Some(if self.big_endian {
            u16::from_be_bytes(b)
        } else {
            u16::from_le_bytes(b)
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = *self.data.get(at..)?.first_chunk()?;
        Some(if self.big_endian {
            u32::from_be_bytes(b)
        } else {
            u32::from_le_bytes(b)
        })
    }

    /// Etiketin (12 baytlık kayıt) ilk tam sayı değeri; BYTE, SHORT ya da LONG ve yerinde yazılı olanlar.
    fn number(&self, entry: usize) -> Option<u32> {
        match self.u16(entry + 2)? {
            3 => self.u16(entry + 8).map(u32::from),
            4 | 13 => self.u32(entry + 8),
            1 => self.data.get(entry + 8).map(|b| u32::from(*b)),
            _ => None,
        }
    }

    fn rational(&self, entry: usize) -> Option<f32> {
        if self.u16(entry + 2)? != 5 {
            return self.number(entry).map(|n| n as f32);
        }
        let at = self.u32(entry + 8)? as usize;
        let (n, d) = (self.u32(at)?, self.u32(at + 4)?);
        (d != 0).then(|| n as f32 / d as f32)
    }
}

/// Dosyadaki sayfalar. Küçük önizlemeler (NewSubfileType bit 0) ve maskeler sayfa değildir; hiç sayfa
/// kalmazsa ilk resim alınır. Döngülü zincir ilk yinelemede biter. İlk IFD tanınmıyorsa liste boştur.
pub(crate) fn pages(data: &[u8]) -> Result<Pages, ConvertError> {
    let t = Tiff::open(data).ok_or(ConvertError::Decode)?;
    let mut at = t.u32(4).ok_or(ConvertError::Decode)?;
    let mut seen = HashSet::new();
    let mut tags = 0;
    let mut pages = Pages {
        list: Vec::new(),
        cut: false,
    };
    let mut fallback = None;
    while at != 0 && seen.insert(at) {
        if seen.len() > MAX_PAGES || tags > MAX_TAGS {
            return Err(ConvertError::TooLarge);
        }
        let Some((page, whole, count, next)) = read_page(&t, at) else {
            pages.cut = seen.len() > 1;
            break;
        };
        tags += count;
        if whole {
            pages.list.push(page);
        } else if fallback.is_none() {
            fallback = Some(page);
        }
        at = next;
    }
    if pages.list.is_empty() {
        pages.list.extend(fallback);
    }
    Ok(pages)
}

/// `at`'taki IFD: sayfa, tam sayfa mı (önizleme ya da maske değil mi), etiket sayısı, sonraki IFD'nin
/// yeri. Resim tarif etmiyorsa `None`.
fn read_page(t: &Tiff<'_>, at: u32) -> Option<(Page, bool, usize, u32)> {
    let start = at as usize;
    let count = usize::from(t.u16(start)?);
    let link = start + 2 + count * 12;
    let next = t.u32(link)?;
    let (mut size, mut data) = ([0; 2], false);
    let (mut kind, mut old_kind, mut ink) = (0, 0, 0);
    let (mut bits, mut packing, mut turn, mut unit) = (1, 1, 1, 2);
    let (mut samples, mut extra, mut form) = (1, 0, 1);
    let mut dpi = [None; 2];
    for i in 0..count {
        let e = start + 2 + i * 12;
        let n = || t.number(e).unwrap_or(0);
        match t.u16(e)? {
            254 => kind = n(),
            255 => old_kind = n(),
            256 => size[0] = n(),
            257 => size[1] = n(),
            // Üç ve daha çok örnekte burada değerin kendisi değil yeri yazılıdır.
            258 if t.u32(e + 4)? <= 2 => bits = n(),
            259 => packing = n(),
            262 => ink = n(),
            273 | 324 => data = true,
            274 => turn = n(),
            277 => samples = n(),
            282 => dpi[0] = t.rational(e),
            283 => dpi[1] = t.rational(e),
            296 => unit = n(),
            338 => extra = n(),
            339 => form = n(),
            _ => {}
        }
    }
    if size.contains(&0) || !data {
        return None;
    }
    let mut dpi = resolution(dpi, unit);
    if (5..=8).contains(&turn) {
        dpi = dpi.map(|(x, y)| (y, x));
    }
    // Kayan noktalı örnekleri ffmpeg tam sayı sanır; onlar `image`'e gider ve reddedilir.
    let pair = samples == 2 && ink <= 1 && form == 1 && matches!(bits, 8 | 16);
    let second = pair.then_some(match (extra, ink) {
        (1 | 2, 0) => Second::Flipped,
        (1 | 2, _) => Second::Alpha,
        _ => Second::Unknown,
    });
    let page = Page {
        at,
        link,
        dpi,
        // 6: eski JPEG, 7: JPEG.
        photo: matches!(packing, 6 | 7),
        turn: u8::try_from(turn).unwrap_or(1),
        // 2: satır satır G3, 3: G3; 3 numaralı renk türü palet.
        odd: matches!(packing, 2 | 3) || ink == 3 || matches!(bits, 2 | 4) || pair,
        second,
    };
    let whole = kind & (1 | 4) == 0 && old_kind != 2 && ink != 4;
    Some((page, whole, count, next))
}

/// Yatay ve dikey dpi. Birim yoksa (`1`) değerler yalnız pikselin en–boy oranıdır.
fn resolution([x, y]: [Option<f32>; 2], unit: u32) -> Option<(f32, f32)> {
    let (x, y) = (x.or(y)?, y.or(x)?);
    let (x, y) = match unit {
        1 => (96.0, 96.0 * y / x),
        3 => (x * 2.54, y * 2.54),
        _ => (x, y),
    };
    (DPI.contains(&x) && DPI.contains(&y) && (0.25..=4.0).contains(&(x / y))).then_some((x, y))
}

/// Sayfanın resmi ve bütünüyle okunup okunmadığı: `data`'nın başlığı onu tek sayfa gösterecek biçimde
/// değiştirilip çözülür.
fn decode(
    data: &mut [u8],
    page: &Page,
    ctl: &Control<'_>,
) -> Result<(DynamicImage, bool), ConvertError> {
    let big_endian = data.starts_with(b"MM");
    let at = if big_endian {
        page.at.to_be_bytes()
    } else {
        page.at.to_le_bytes()
    };
    data.get_mut(4..8)
        .ok_or(ConvertError::Decode)?
        .copy_from_slice(&at);
    // Çözücü kendini gösteren sayfayı reddeder; zincir zaten okundu.
    data.get_mut(page.link..page.link + 4)
        .ok_or(ConvertError::Decode)?
        .fill(0);
    if page.odd {
        return decode_odd(data, page, ctl);
    }
    raster::decode_bytes(data).map(|i| (i, true))
}

/// İlk sayfa, ffmpeg'le. Bozuk satırı olan faksın okunabilen bölümü de alınır.
fn decode_odd(
    data: &[u8],
    page: &Page,
    ctl: &Control<'_>,
) -> Result<(DynamicImage, bool), ConvertError> {
    let pixels = (raster::MAX_ALLOC / 4).to_string();
    let job = Job {
        args: args([
            "-protocol_whitelist",
            "pipe",
            "-max_pixels",
            &pixels,
            "-noautorotate",
            "-f",
            "tiff_pipe",
            // Borudan okurken dosyanın boyu bilinmez.
            "-frame_size",
            &data.len().to_string(),
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            "-c:v",
            "png",
            "-f",
            "image2pipe",
            "pipe:1",
        ]),
        stdout: Stdout::Capture,
        stdin: Some(data),
        range: (0.0, 0.0),
        duration: None,
        h264: None,
    };
    let done = video::run(&video::locate()?, job, &Reporter::new(ctl, 0.0))?;
    let mut image = image::load_from_memory_with_format(&done.stdout, image::ImageFormat::Png)
        .map_err(|_| ConvertError::Decode)?;
    if let Some(o) = Orientation::from_exif(page.turn) {
        image.apply_orientation(o);
    }
    if let Some(s) = page.second {
        image = settle(image, s);
    }
    Ok((image, !done.complained))
}

/// ffmpeg'in saydamlık diye verdiği ikinci örneği düzeltir.
fn settle(image: DynamicImage, second: Second) -> DynamicImage {
    match (second, image) {
        (Second::Flipped, DynamicImage::ImageLumaA8(mut i)) => {
            i.pixels_mut().for_each(|p| p[1] = !p[1]);
            i.into()
        }
        (Second::Flipped, DynamicImage::ImageLumaA16(mut i)) => {
            i.pixels_mut().for_each(|p| p[1] = !p[1]);
            i.into()
        }
        (Second::Unknown, i @ DynamicImage::ImageLumaA8(_)) => i.to_luma8().into(),
        (Second::Unknown, i @ DynamicImage::ImageLumaA16(_)) => i.to_luma16().into(),
        (_, i) => i,
    }
}

/// Küçültülecek dosyanın tek sayfası. Başka sayfası varsa (okunamasa da) iş durur: sonuç onları
/// göstermeden kaybederdi.
pub(crate) fn only_page(
    mut data: Vec<u8>,
    ctl: &Control<'_>,
) -> Result<DynamicImage, ConvertError> {
    let pages = pages(&data)?;
    if pages.list.len() > 1 || pages.cut {
        return Err(ConvertError::ManyPages);
    }
    first_page(&mut data, &pages, ctl).map(|(image, _)| image)
}

/// Tek sayfalı dosyanın resmi ([`decode`]); ilk IFD önizlemeyse asıl resim alınır.
fn first_page(
    data: &mut [u8],
    pages: &Pages,
    ctl: &Control<'_>,
) -> Result<(DynamicImage, bool), ConvertError> {
    match pages.list.first() {
        Some(page) => decode(data, page, ctl),
        None => raster::decode_bytes(data).map(|i| (i, true)),
    }
}

pub(crate) fn convert(
    src: &Path,
    to: Format,
    opts: &Options,
    ctl: &Control<'_>,
    dir: &Path,
    stem: &OsStr,
) -> Result<Output, ConvertError> {
    let mut data = std::fs::read(src).map_err(|e| ConvertError::from_read(&e))?;
    let pages = pages(&data)?;
    let total = pages.list.len();
    let mut lost = pages.cut;
    let notes = |lost| if lost { vec!["damaged"] } else { vec![] };

    // Taranmış tek sayfa da PDF'te kâğıdının boyundadır; çözünürlüğü yazılı değilse öteki resimler gibi.
    let sized = |p: &Page| p.dpi.is_some_and(|d| d != (96.0, 96.0));
    let paper = to == Format::Pdf && pages.list.first().is_some_and(sized);
    if total < 2 && !paper {
        let (image, whole) = first_page(&mut data, &pages, ctl)?;
        let loaded = raster::Loaded::plain(image);
        return crate::single(&loaded, to, opts, ctl, dir, stem, notes(lost || !whole));
    }

    let mut done = 0;
    let mut each =
        |write: &mut dyn FnMut(usize, &Page, DynamicImage) -> Result<(), ConvertError>| {
            for (i, page) in pages.list.iter().enumerate() {
                ctl.check()?;
                match decode(&mut data, page, ctl) {
                    Ok((img, whole)) => {
                        write(i + 1, page, img)?;
                        done += 1;
                        lost |= !whole;
                    }
                    // Öteki sayfalar yine çevrilir, eksik olduğu söylenir.
                    Err(ConvertError::Decode) => lost = true,
                    Err(e) => return Err(e),
                }
                (ctl.progress)(at(i + 1, total));
            }
            ctl.check()?;
            if done == 0 {
                return Err(ConvertError::Decode);
            }
            Ok(())
        };

    if to == Format::Pdf {
        let mut pdf = PdfPages::create(dir)?;
        each(&mut |_, page, img| pdf.add(&img, page.dpi, page.photo))?;
        let file = pdf.finish(dir, stem)?;
        (ctl.progress)(1.0);
        return Ok(Output {
            files: vec![file],
            dir: None,
            notes: notes(lost),
        });
    }

    let mut out = PagesDir::create(dir, stem, total, to)?;
    (ctl.dir_created)(out.path());
    each(&mut |n, _, img| {
        let bytes = crate::encode_raster(&img, to, opts, None, ctl, at(n - 1, total))?;
        out.add(n, &bytes)
    })?;
    let (dir, files) = out.finish();
    (ctl.progress)(1.0);
    Ok(Output {
        files,
        dir: Some(dir),
        notes: notes(lost),
    })
}

/// `done` sayfa bitince ilerleme (`pdf_in` ile aynı).
fn at(done: usize, total: usize) -> f32 {
    0.05 + 0.9 * (done as f32 / total as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Yalnız `image`'in tanımadığı türler ffmpeg'e gider. Üç örnekli resimde "bit sayısı" bir adrestir; ilk
    /// yarısı 2 ya da 4 olan adres (büyük uçlu, 128 KB'tan büyük dosya) bit sayısı sanılmamalı.
    #[test]
    fn only_unknown_kinds_take_the_other_decoder() {
        let odd = |big_endian: bool, tags: &[(u16, u16, u32, u32)]| {
            let u16 = |v: u16| {
                if big_endian {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            let u32 = |v: u32| {
                if big_endian {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            let mut b = if big_endian { *b"MM\0*" } else { *b"II*\0" }.to_vec();
            b.extend(u32(8));
            let size = [(256, 4, 1, 9), (257, 4, 1, 9), (273, 4, 1, 8)];
            b.extend(u16((size.len() + tags.len()) as u16));
            for &(tag, kind, count, value) in size.iter().chain(tags) {
                b.extend(u16(tag));
                b.extend(u16(kind));
                b.extend(u32(count));
                match (kind, count) {
                    (3, 1) => b.extend([u16(value as u16), [0; 2]].concat()),
                    _ => b.extend(u32(value)),
                }
            }
            b.extend([0; 4]);
            pages(&b).unwrap().list[0].odd
        };
        for big_endian in [false, true] {
            for at in [0x0002_0010, 0x0004_0010, 0x0010_0002, 0x0010_0004] {
                assert!(!odd(big_endian, &[(258, 3, 3, at), (262, 3, 1, 2)]));
            }
            assert!(!odd(big_endian, &[(258, 3, 1, 8), (259, 3, 1, 5)]));
            assert!(!odd(big_endian, &[(258, 3, 1, 1), (259, 3, 1, 4)]));
            // 4 bit gri, G3, palet.
            assert!(odd(big_endian, &[(258, 3, 1, 4)]));
            assert!(odd(big_endian, &[(258, 3, 1, 1), (259, 3, 1, 3)]));
            assert!(odd(big_endian, &[(258, 3, 1, 8), (262, 3, 1, 3)]));
            // İki örnekli gri; kayan noktalıysa ffmpeg'e verilmez.
            let grey = [(258, 3, 2, 0x0010_0010), (262, 3, 1, 1), (277, 3, 1, 2)];
            assert!(odd(big_endian, &grey));
            let float = [&grey[..], &[(339, 3, 2, 0x0003_0003)]].concat();
            assert!(!odd(big_endian, &float));
        }
    }
}
