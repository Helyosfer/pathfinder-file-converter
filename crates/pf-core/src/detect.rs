use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use crate::format::Format;

/// Türü bulmak için okunan en çok bayt. ZIP tabanlı belgelerde (docx, xlsx …) iç dosya
/// adları ilk birkaç on KB içinde yer alır.
const SNIFF_LEN: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    pub format: Format,
    /// Uzantı var ama içerikle uyuşmuyor (PNG içerikli `foto.jpg` gibi).
    pub ext_mismatch: bool,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DetectError {
    #[error("not found")]
    NotFound,
    #[error("is a directory")]
    Directory,
    #[error("permission denied")]
    Permission,
    #[error("empty file")]
    Empty,
    #[error("unknown format")]
    Unknown,
    #[error("read failed")]
    Io,
}

impl DetectError {
    /// Arayüzün çevirdiği kısa kod.
    pub fn code(&self) -> &'static str {
        match self {
            DetectError::NotFound => "notFound",
            DetectError::Directory => "directory",
            DetectError::Permission => "permission",
            DetectError::Empty => "empty",
            DetectError::Unknown => "unknown",
            DetectError::Io => "io",
        }
    }
}

/// Dosyanın biçimini içeriğinden bulur; uzantıya yalnızca içerik bir şey söylemediğinde ya da
/// içerik birden çok biçime uyabildiğinde (ZIP tabanlı belgeler) başvurulur.
pub fn detect(path: &Path) -> Result<Detected, DetectError> {
    let meta = std::fs::metadata(path).map_err(io_err)?;
    if meta.is_dir() {
        return Err(DetectError::Directory);
    }
    let mut buf = Vec::with_capacity(SNIFF_LEN.min(meta.len() as usize));
    File::open(path)
        .map_err(io_err)?
        .take(SNIFF_LEN as u64)
        .read_to_end(&mut buf)
        .map_err(io_err)?;
    let ext = path.extension().and_then(|e| e.to_str());
    detect_bytes(&buf, ext)
}

fn io_err(e: std::io::Error) -> DetectError {
    match e.kind() {
        std::io::ErrorKind::NotFound => DetectError::NotFound,
        std::io::ErrorKind::PermissionDenied => DetectError::Permission,
        std::io::ErrorKind::IsADirectory => DetectError::Directory,
        _ => DetectError::Io,
    }
}

pub fn detect_bytes(buf: &[u8], ext: Option<&str>) -> Result<Detected, DetectError> {
    if buf.is_empty() {
        return Err(DetectError::Empty);
    }
    let by_ext = ext.and_then(Format::from_ext);
    let by_content = heif_brand(buf)
        .or_else(|| matroska_doctype(buf))
        .or_else(|| infer::get(buf).and_then(|t| from_mime(t.mime_type(), by_ext)));
    let format = match by_content {
        Some(f) => f,
        None if looks_like_svg(buf) => Format::Svg,
        None => return Err(DetectError::Unknown),
    };
    Ok(Detected {
        format,
        ext_mismatch: ext.is_some_and(|_| by_ext != Some(format)),
    })
}

/// `by_ext`, içeriğin tek başına ayırt edemediği durumlarda (genel ZIP ya da OLE kabı,
/// MP4 ailesi) karar vermek için kullanılır.
fn from_mime(mime: &str, by_ext: Option<Format>) -> Option<Format> {
    use Format::*;
    let f = match mime {
        "image/png" => Png,
        "image/jpeg" => Jpeg,
        "image/webp" => Webp,
        "image/gif" => Gif,
        "image/bmp" => Bmp,
        "image/tiff" => Tiff,
        "image/vnd.microsoft.icon" => Ico,
        "image/avif" => Avif,
        "image/heif" => Heic,
        "image/jxl" => Jxl,
        "application/pdf" => Pdf,
        "video/mp4" | "video/x-m4v" => match by_ext {
            Some(M4a) => M4a,
            Some(Mov) => Mov,
            _ => Mp4,
        },
        "video/quicktime" => Mov,
        "video/x-matroska" => Mkv,
        "video/webm" => Webm,
        "video/x-msvideo" => Avi,
        "audio/mpeg" => Mp3,
        "audio/x-wav" => Wav,
        "audio/x-flac" => Flac,
        "audio/ogg" | "audio/opus" => Ogg,
        "audio/m4a" | "audio/aac" => M4a,
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Docx,
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Pptx,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Xlsx,
        "application/vnd.oasis.opendocument.text" => Odt,
        "application/msword" => Doc,
        "application/rtf" => Rtf,
        "application/zip" => match by_ext {
            Some(f @ (Docx | Pptx | Xlsx | Odt)) => f,
            _ => return None,
        },
        "application/x-ole-storage" => match by_ext {
            Some(Doc) => Doc,
            _ => return None,
        },
        _ => return None,
    };
    Some(f)
}

/// HEIF ailesi `ftyp` kutusundaki markalardan tanınır. `infer` yalnızca ana marka `heic`/`heix`
/// ya da `mif1` + `heic` birleşimine bakar; kameraların yazdığı başka birleşimler (`mif1` +
/// `heix`, `msf1` + `hevc` …) de HEVC ile kodlanmış HEIF'tir.
fn heif_brand(buf: &[u8]) -> Option<Format> {
    if buf.len() < 16 || &buf[4..8] != b"ftyp" {
        return None;
    }
    let size = u32::from_be_bytes(buf[0..4].try_into().ok()?) as usize;
    let end = size.min(buf.len());
    if end < 16 {
        return None;
    }
    // Ana marka (8..12), alt sürüm (12..16), sonra uyumlu markalar.
    let major: &[u8; 4] = buf[8..12].try_into().ok()?;
    let brands = std::iter::once(major).chain(buf[16..end].as_chunks::<4>().0);
    let mut avif = false;
    for b in brands {
        match b {
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" => return Some(Format::Heic),
            b"avif" | b"avis" => avif = true,
            _ => {}
        }
    }
    avif.then_some(Format::Avif)
}

/// Matroska ve WebM aynı kaptır (EBML); ayrımı başlıktaki `DocType` öğesi yapar. `infer`
/// bu öğeyi yalnızca iki sabit konumda arıyor; ffmpeg'in (ve başka yazılımların) yazdığı
/// başlıklarda konum farklı olduğundan MKV'yi WebM sanıyordu. Burada başlık öğe öğe okunur.
fn matroska_doctype(buf: &[u8]) -> Option<Format> {
    let (id, mut pos) = ebml_id(buf, 0)?;
    if id != 0x1A45_DFA3 {
        return None;
    }
    let (size, n) = ebml_size(buf, pos)?;
    pos += n;
    let end = pos
        .saturating_add(usize::try_from(size).ok()?)
        .min(buf.len());
    while pos < end {
        let (id, n) = ebml_id(buf, pos)?;
        pos += n;
        let (size, n) = ebml_size(buf, pos)?;
        pos += n;
        let size = usize::try_from(size).ok()?;
        let data = buf.get(pos..pos.checked_add(size)?)?;
        if id == 0x4282 {
            let doc = data.split(|&b| b == 0).next().unwrap_or(&[]);
            return match doc {
                b"matroska" => Some(Format::Mkv),
                b"webm" => Some(Format::Webm),
                _ => None,
            };
        }
        pos += size;
    }
    None
}

/// EBML öğe kimliği (işaret biti dahil, 1–4 bayt) ve uzunluğu.
fn ebml_id(buf: &[u8], pos: usize) -> Option<(u32, usize)> {
    let first = *buf.get(pos)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    let bytes = buf.get(pos..pos + len)?;
    Some((
        bytes.iter().fold(0u32, |a, &b| (a << 8) | u32::from(b)),
        len,
    ))
}

/// EBML boyutu (işaret biti atılmış, 1–8 bayt) ve uzunluğu.
fn ebml_size(buf: &[u8], pos: usize) -> Option<(u64, usize)> {
    let first = *buf.get(pos)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let bytes = buf.get(pos..pos + len)?;
    let mut v = u64::from(first) & (0xFF >> len);
    for &b in &bytes[1..] {
        v = (v << 8) | u64::from(b);
    }
    Some((v, len))
}

/// SVG metin tabanlıdır, sihirli baytı yoktur: baştaki BOM/boşluk/XML bildirimi ve yorumlardan
/// sonra `<svg` etiketi aranır.
fn looks_like_svg(buf: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(&buf[..buf.len().min(4096)]).or_else(|e| {
        // Okunan parça çok baytlı bir karakterin ortasında bitmiş olabilir.
        std::str::from_utf8(&buf[..e.valid_up_to()])
    }) else {
        return false;
    };
    let mut rest = text.trim_start_matches('\u{feff}');
    // İlk öğe `<svg` olmalı; önündeki XML bildirimi, işleme yönergeleri, yorumlar ve
    // DOCTYPE atlanır. İçinde SVG bulunan bir HTML belgesi SVG sayılmaz.
    loop {
        rest = rest.trim_start();
        let skip_to = if rest.starts_with("<?") {
            rest.find("?>").map(|i| i + 2)
        } else if rest.starts_with("<!--") {
            rest.find("-->").map(|i| i + 3)
        } else if rest.starts_with("<!DOCTYPE") || rest.starts_with("<!doctype") {
            if !rest[9..]
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("svg")
            {
                return false;
            }
            rest.find('>').map(|i| i + 1)
        } else {
            return rest.starts_with("<svg")
                && rest[4..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/');
        };
        match skip_to {
            Some(i) => rest = &rest[i..],
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0";
    const PDF: &[u8] = b"%PDF-1.7\n";

    #[test]
    fn content_wins_over_extension() {
        let d = detect_bytes(PNG, Some("jpg")).unwrap();
        assert_eq!(d.format, Format::Png);
        assert!(d.ext_mismatch);
    }

    #[test]
    fn matching_extension_and_aliases() {
        assert!(!detect_bytes(JPEG, Some("jpeg")).unwrap().ext_mismatch);
        assert!(!detect_bytes(JPEG, Some("JPG")).unwrap().ext_mismatch);
        assert!(!detect_bytes(PDF, Some("pdf")).unwrap().ext_mismatch);
    }

    #[test]
    fn no_extension_is_not_a_mismatch() {
        let d = detect_bytes(PNG, None).unwrap();
        assert_eq!(d.format, Format::Png);
        assert!(!d.ext_mismatch);
    }

    #[test]
    fn svg_variants() {
        for src in [
            "<svg xmlns='http://www.w3.org/2000/svg'/>",
            "\u{feff}  <?xml version='1.0'?>\n<svg/>",
            "<!-- logo -->\n<svg width='1'/>",
            "<!DOCTYPE svg PUBLIC '-//W3C//DTD SVG 1.1//EN' ''><svg/>",
        ] {
            assert_eq!(
                detect_bytes(src.as_bytes(), Some("svg")).unwrap().format,
                Format::Svg,
                "{src}"
            );
        }
        assert_eq!(
            detect_bytes(b"<html><body/></html>", Some("svg")),
            Err(DetectError::Unknown)
        );
        assert_eq!(
            detect_bytes(b"<?xml version='1.0'?><note/>", None),
            Err(DetectError::Unknown)
        );
        assert_eq!(
            detect_bytes(b"<!DOCTYPE html><html><svg/></html>", Some("svg")),
            Err(DetectError::Unknown)
        );
        assert_eq!(detect_bytes(b"<svgfoo/>", None), Err(DetectError::Unknown));
    }

    #[test]
    fn plain_text_and_garbage_are_unknown() {
        assert_eq!(
            detect_bytes(b"hello", Some("png")),
            Err(DetectError::Unknown)
        );
        assert_eq!(detect_bytes(&[0u8; 64], None), Err(DetectError::Unknown));
    }

    #[test]
    fn empty_is_reported() {
        assert_eq!(detect_bytes(b"", Some("png")), Err(DetectError::Empty));
    }

    #[test]
    fn generic_zip_needs_office_extension() {
        let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        assert_eq!(detect_bytes(zip, Some("zip")), Err(DetectError::Unknown));
    }

    fn ftyp(major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
        let mut b = (((compatible.len() * 4) + 16) as u32)
            .to_be_bytes()
            .to_vec();
        b.extend_from_slice(b"ftyp");
        b.extend_from_slice(major);
        b.extend_from_slice(&[0; 4]);
        for c in compatible {
            b.extend_from_slice(*c);
        }
        b.extend_from_slice(b"\0\0\0\x08meta");
        b
    }

    #[test]
    fn heif_brands() {
        let heic = |b: Vec<u8>| detect_bytes(&b, Some("heic")).map(|d| d.format);
        assert_eq!(heic(ftyp(b"heic", &[b"mif1"])), Ok(Format::Heic));
        assert_eq!(heic(ftyp(b"mif1", &[b"mif1", b"heic"])), Ok(Format::Heic));
        assert_eq!(heic(ftyp(b"mif1", &[b"miaf", b"heix"])), Ok(Format::Heic));
        assert_eq!(heic(ftyp(b"msf1", &[b"hevc"])), Ok(Format::Heic));
        assert_eq!(heic(ftyp(b"avif", &[b"mif1"])), Ok(Format::Avif));
        assert_eq!(heic(ftyp(b"mif1", &[b"avif"])), Ok(Format::Avif));
        // Yalnızca mif1: kodlayıcısı bilinmiyor (JPEG, AVC, sıkıştırılmamış …).
        assert_eq!(heic(ftyp(b"mif1", &[b"mif1"])), Err(DetectError::Unknown));
        // Kutu boyu tamponu aşıyorsa tampon kadarı okunur; kısa kutu reddedilir.
        let mut long = ftyp(b"mif1", &[b"heic"]);
        long[3] = 200;
        assert_eq!(heic(long), Ok(Format::Heic));
        let mut short = ftyp(b"heic", &[]);
        short[3] = 4;
        assert_eq!(heif_brand(&short), None);
    }

    fn ebml(doctype: &[u8], pad: usize) -> Vec<u8> {
        // EBMLVersion (4286) ve isteğe bağlı dolgu (EBMLMaxIDLength 42F2) öğeleri DocType'tan
        // önce: ffmpeg'in başlığındaki gibi değişken konum.
        let mut body = vec![0x42, 0x86, 0x81, 0x01];
        for _ in 0..pad {
            body.extend_from_slice(&[0x42, 0xF2, 0x81, 0x04]);
        }
        body.extend_from_slice(&[0x42, 0x82, 0x80 | doctype.len() as u8]);
        body.extend_from_slice(doctype);
        let mut b = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80 | body.len() as u8];
        b.extend(body);
        b.extend_from_slice(&[0x18, 0x53, 0x80, 0x67]);
        b
    }

    #[test]
    fn matroska_and_webm_by_doctype() {
        for pad in [0, 3] {
            let mkv = ebml(b"matroska", pad);
            assert_eq!(detect_bytes(&mkv, Some("mkv")).unwrap().format, Format::Mkv);
            let d = detect_bytes(&ebml(b"webm", pad), Some("mkv")).unwrap();
            assert_eq!(d.format, Format::Webm);
            assert!(d.ext_mismatch);
        }
        // Yalnızca ses taşıyan kaplar aynı biçim sayılır (.mka, .weba).
        assert!(
            !detect_bytes(&ebml(b"matroska", 1), Some("mka"))
                .unwrap()
                .ext_mismatch
        );
        // Kesik ya da bozuk başlık paniğe yol açmaz.
        let full = ebml(b"matroska", 2);
        for n in 0..full.len() {
            let _ = detect_bytes(&full[..n], None);
        }
        assert_eq!(
            matroska_doctype(&[0x1A, 0x45, 0xDF, 0xA3, 0xFF, 0x00]),
            None
        );
    }

    #[test]
    fn jpeg_xl_codestream_and_container() {
        // Düz kod akışı (FF 0A) ve ISO BMFF kapsayıcısı (`JXL ` imzalı kutu).
        let bare = b"\xff\x0a\xfa\x7f\x01\x90\x08\x06\x01\x00\x48\x00\x4b\x38";
        let boxed = b"\0\0\0\x0cJXL \x0d\x0a\x87\x0a\0\0\0\x14ftypjxl ";
        for b in [&bare[..], &boxed[..]] {
            let d = detect_bytes(b, Some("jxl")).unwrap();
            assert_eq!(d.format, Format::Jxl);
            assert!(!d.ext_mismatch);
        }
        // Uzantısı yanlış olsa da içerikten tanınır.
        assert_eq!(detect_bytes(bare, Some("jpg")).unwrap().format, Format::Jxl);
    }

    #[test]
    fn files_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        std::fs::write(&p, PNG).unwrap();
        assert_eq!(detect(&p).unwrap().format, Format::Png);

        assert_eq!(detect(dir.path()), Err(DetectError::Directory));
        assert_eq!(
            detect(&dir.path().join("yok.png")),
            Err(DetectError::NotFound)
        );

        let e = dir.path().join("bos.png");
        std::fs::write(&e, b"").unwrap();
        assert_eq!(detect(&e), Err(DetectError::Empty));
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("gizli.png");
        std::fs::write(&p, PNG).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
        // root olarak çalışırken izin denetimi yoktur; o durumda sınanacak bir şey kalmaz.
        if File::open(&p).is_err() {
            assert_eq!(detect(&p), Err(DetectError::Permission));
        }
    }
}
