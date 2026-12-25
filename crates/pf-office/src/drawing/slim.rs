//! Resimlerin belleği ve dosya boyu. Dizilen belgedeki bütün resimler açılmış hâlde aynı anda bellekte
//! durur; telefon fotoğraflarından yapılmış uzun bir sunum böyle gigabaytlar tutar.

use std::cell::Cell;
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
};
use typst::foundations::Bytes;

use crate::typeset::Images;

/// Bir belgedeki bütün resimlerin en çok noktası (3 bayttan 1,2 GB).
const ALL: u64 = 400_000_000;
/// Resimler `LEAST`e indiği hâlde aşılıyorsa izin verilen fazlası.
const MORE: u64 = ALL / 2;
/// Bir resim bundan küçültülmez: tam slaytta 150–200 dpi.
const LEAST: u64 = 2_000_000;
/// Yüzlerce fotoğrafta o da çok tutar: fazlası da yetmiyorsa buna kadar inilir.
const TINY: u64 = 300_000;

/// Yeniden yazılan fotoğrafın niteliği; `EASY`, zaten sıkı yazılmış olanın küçülürken büyümemesi için.
pub(super) const QUALITY: u8 = 90;
const EASY: u8 = 70;

thread_local! {
    /// [`within`]in verdiği yer.
    static LEFT: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Bir belgenin resimlerine ayrılan yer; [`within`] içindeyse onun kalanı.
pub(crate) fn room() -> Cell<u64> {
    Cell::new(LEFT.get().unwrap_or(ALL + MORE))
}

/// `work`ün dizdiği belge, resimlerinin yerini `room`dan alır: ODS'nin sayfalarındaki çizimler ayrı
/// birer belge olarak dizilir ama yer hepsinindir.
pub(crate) fn within<T>(room: &Cell<u64>, work: impl FnOnce() -> T) -> T {
    let outer = LEFT.replace(Some(room.get()));
    let done = work();
    room.set(LEFT.replace(outer).unwrap_or(0));
    done
}

/// Toplam yeri aşıyorsa en büyük resimleri eşit boya indirir; ötekilere dokunulmaz.
pub(crate) fn slim(images: &mut Images) {
    let left = room().get();
    let used = slim_to(images, [left.saturating_sub(MORE), left], [LEAST, TINY]);
    LEFT.set(LEFT.get().map(|_| left.saturating_sub(used)));
}

/// `all`: istenen toplam; resimler onun için `least`ten küçültülmez. `most_all`: aşılmaması için
/// `tiny`ye kadar inilen toplam. Kalan resimlerin toplam noktasını döndürür.
fn slim_to(images: &mut Images, [all, most_all]: [u64; 2], [least, tiny]: [u64; 2]) -> u64 {
    let mut sizes: Vec<(u64, String)> = images
        .iter()
        .filter_map(|(name, data)| {
            let r = ImageReader::new(Cursor::new(data.as_slice()));
            let (w, h) = r.with_guessed_format().ok()?.into_dimensions().ok()?;
            Some((u64::from(w) * u64::from(h), name.clone()))
        })
        .collect();
    let total = sizes.iter().map(|s| s.0).sum::<u64>();
    if total <= all {
        return total;
    }
    // Küçükler olduğu gibi kalır, onlardan artan yeri büyükler eşit bölüşür.
    sizes.sort();
    let mut left = all;
    let mut most = least;
    for (i, (size, _)) in sizes.iter().enumerate() {
        most = left / (sizes.len() - i) as u64;
        if *size > most {
            break;
        }
        left -= size;
    }
    let least = (most_all / sizes.len() as u64).clamp(tiny, least);
    let most = most.max(least);
    let large: Vec<&str> = sizes
        .iter()
        .filter(|s| s.0 > most)
        .map(|s| s.1.as_str())
        .collect();
    let made = Mutex::new(vec![]);
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|s| {
        // Aynı anda açılan büyük resimler de yer tutar.
        for _ in 0..workers.min(4).min(large.len()) {
            s.spawn(|| {
                while let Some(name) = large.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let small = images.get(*name).and_then(|d| shrink(d, most));
                    if let (Some(d), Ok(mut m)) = (small, made.lock()) {
                        m.push(((*name).to_owned(), d));
                    }
                }
            });
        }
    });
    for (name, data) in made.into_inner().unwrap_or_default() {
        images.insert(name, Bytes::new(data));
    }
    sizes.iter().map(|s| s.0.min(most)).sum()
}

/// Resmin en çok `most` noktalı hâli, aynı biçimde.
fn shrink(data: &[u8], most: u64) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    // Motor biçimi dosyanın adından anlar; ötekiler yeniden yazılmaz.
    let format = reader.format()?;
    if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png) {
        return None;
    }
    reader.limits(Limits::default());
    let mut decoder = reader.into_decoder().ok()?;
    // CMYK açılırken RGB'ye çevrilir; profili artık ona uymaz.
    let profile = match decoder.original_color_type() {
        ExtendedColorType::Cmyk8 => None,
        _ => decoder.icc_profile().ok().flatten(),
    };
    let picture = fit(DynamicImage::from_decoder(decoder).ok()?, most);
    let photo = format == ImageFormat::Jpeg;
    let made = write(&picture, photo.then_some(QUALITY), profile.clone())?;
    if photo && made.len() > data.len() {
        return write(&picture, Some(EASY), profile);
    }
    Some(made)
}

/// En çok `most` noktaya küçültür.
pub(super) fn fit(picture: DynamicImage, most: u64) -> DynamicImage {
    let (w, h) = (picture.width(), picture.height());
    let size = u64::from(w) * u64::from(h);
    if size <= most {
        return picture;
    }
    let k = (most as f64 / size as f64).sqrt();
    let to = |v: u32| ((f64::from(v) * k) as u32).max(1);
    picture.resize_exact(to(w), to(h), FilterType::Triangle)
}

/// `photo`: saydamlığı olmayan fotoğrafın niteliği; kayıplı ama küçük yazılır.
pub(super) fn write(
    picture: &DynamicImage,
    photo: Option<u8>,
    profile: Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let mut out = Cursor::new(vec![]);
    let Some(quality) = photo else {
        // Renk profili PNG'ye de geçer.
        let mut png = PngEncoder::new(&mut out);
        if let Some(p) = profile {
            let _ = png.set_icc_profile(p);
        }
        picture.write_with_encoder(png).ok()?;
        return Some(out.into_inner());
    };
    let mut jpeg = JpegEncoder::new_with_quality(&mut out, quality);
    if let Some(p) = profile {
        let _ = jpeg.set_icc_profile(p);
    }
    match picture {
        DynamicImage::ImageLuma8(g) => g.write_with_encoder(jpeg).ok()?,
        p => p.to_rgb8().write_with_encoder(jpeg).ok()?,
    }
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Fonts, Locale};
    use std::io::Write;

    /// Fotoğraf dolu Word belgesi, tablo ve OpenDocument da sunum gibi küçültülür; 400 fotoğraflı bir
    /// rapor 4 GB'ı aşıyordu.
    #[test]
    fn photos_shrink_in_every_kind_of_document() {
        let photo = picture(800, ImageFormat::Jpeg, 9);
        let data = super::super::metafile::base64(&photo);
        let flat = |kind: &str, before: &str, after: &str| {
            format!(
                r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.{kind}"><office:body><office:{kind}>{before}<draw:frame svg:x="1cm" svg:y="1cm" svg:width="5cm" svg:height="5cm"><draw:image><office:binary-data>{data}</office:binary-data></draw:image></draw:frame>{after}</office:{kind}></office:body></office:document>"#
            )
        };
        let text = flat("text", "<text:p>", "</text:p>");
        let sheet = flat(
            "spreadsheet",
            r#"<table:table table:name="a"><table:shapes>"#,
            "</table:shapes><table:table-row><table:table-cell><text:p>5</text:p></table:table-cell></table:table-row></table:table>",
        );
        let mut book = zip::ZipWriter::new(Cursor::new(vec![]));
        let rels = |id: &str, kind: &str, target: &str| {
            format!(r#"<Relationships><Relationship Id="{id}" Type="x/{kind}" Target="{target}"/></Relationships>"#).into_bytes()
        };
        for (name, body) in [
            ("_rels/.rels", rels("a", "officeDocument", "xl/workbook.xml")),
            ("xl/workbook.xml", br#"<workbook xmlns:r="r"><sheets><sheet name="S" sheetId="1" r:id="s"/></sheets></workbook>"#.to_vec()),
            ("xl/_rels/workbook.xml.rels", rels("s", "worksheet", "s.xml")),
            ("xl/s.xml", br#"<worksheet xmlns:r="r"><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><drawing r:id="d"/></worksheet>"#.to_vec()),
            ("xl/_rels/s.xml.rels", rels("d", "drawing", "d.xml")),
            ("xl/d.xml", br#"<wsDr xmlns:a="a" xmlns:r="r"><oneCellAnchor><from><col>0</col><colOff>0</colOff><row>0</row><rowOff>0</rowOff></from><ext cx="1270000" cy="1270000"/><pic><blipFill><a:blip r:embed="p"/></blipFill><spPr/></pic></oneCellAnchor></wsDr>"#.to_vec()),
            ("xl/_rels/d.xml.rels", rels("p", "image", "p.jpg")),
            ("xl/p.jpg", photo.to_vec()),
        ] {
            book.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            book.write_all(&body).unwrap();
        }
        let book = book.finish().unwrap().into_inner();
        let fonts = Fonts::bundled();
        let kinds: [&dyn Fn() -> crate::Rendered; 3] = [
            &|| crate::odt_to_pdf(text.as_bytes(), &fonts).unwrap(),
            &|| crate::ods_to_pdf(sheet.as_bytes(), Locale::En, &fonts).unwrap(),
            &|| crate::xlsx_to_pdf(&book, Locale::En, &fonts).unwrap(),
        ];
        for (i, make) in kinds.iter().enumerate() {
            let wide = |room: Option<u64>| {
                let pdf = match room {
                    Some(n) => within(&Cell::new(n), make).pdf,
                    None => make().pdf,
                };
                let at = pdf.windows(7).position(|w| w == b"/Width ").unwrap() + 7;
                let digits = pdf[at..].iter().take_while(|b| b.is_ascii_digit());
                digits.fold(0, |n, d| n * 10 + u32::from(d - b'0'))
            };
            assert_eq!((wide(None), wide(Some(0))), (800, 547), "{i}");
        }
    }

    fn picture(side: u32, format: ImageFormat, shade: u8) -> Bytes {
        let p = image::RgbImage::from_fn(side, side, |x, y| {
            image::Rgb([(x * 7) as u8, (y * 5) as u8, shade])
        });
        let mut out = Cursor::new(vec![]);
        p.write_to(&mut out, format).unwrap();
        Bytes::new(out.into_inner())
    }

    #[test]
    fn only_the_largest_pictures_shrink_and_only_when_needed() {
        let list = [
            ("a.jpg", 200, ImageFormat::Jpeg),
            ("b.png", 160, ImageFormat::Png),
            ("c.png", 40, ImageFormat::Png),
        ];
        let make = || -> Images {
            list.iter()
                .map(|(n, s, f)| ((*n).to_owned(), picture(*s, *f, 9)))
                .collect()
        };
        let side = |i: &Images, n: &str| {
            let p = image::load_from_memory(&i[n]).unwrap();
            (p.width(), image::guess_format(&i[n]).unwrap())
        };
        // Toplam 67.200 nokta.
        let mut whole = make();
        assert_eq!(slim_to(&mut whole, [70_000; 2], [100; 2]), 67_200);
        assert_eq!(whole, make());
        // 21.600'lük yerden küçük olan 1.600 alır, ötekiler 10.000'er: 100 × 100.
        let mut less = make();
        assert_eq!(slim_to(&mut less, [21_600; 2], [100; 2]), 21_600);
        assert_eq!(side(&less, "a.jpg"), (100, ImageFormat::Jpeg));
        assert_eq!(side(&less, "b.png"), (100, ImageFormat::Png));
        assert_eq!(less["c.png"], make()["c.png"]);
        // En küçük boyun altına inilmez; açılamayan resim olduğu gibi kalır.
        let mut floor = make();
        floor.insert("d.jpg".into(), Bytes::new(b"bozuk".to_vec()));
        slim_to(&mut floor, [1; 2], [14_400; 2]);
        assert_eq!(side(&floor, "a.jpg").0, 120);
        assert_eq!(floor["d.jpg"].as_slice(), b"bozuk");
        // Resim çoksa o boy da küçülür: üçüne 30.000 noktadan 10.000'er düşer.
        let mut many = make();
        slim_to(&mut many, [20_000, 30_000], [14_400, 400]);
        assert_eq!(side(&many, "a.jpg").0, 100);
        // Yer, belgenin bölümleri arasında ortaktır.
        let room = Cell::new(70_000);
        within(&room, || slim(&mut make()));
        assert_eq!(room.get(), 2_800);
    }
}
