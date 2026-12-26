use std::borrow::Cow;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use crate::format::Format;
use crate::timing;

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
    // UTF-16 metinde sıfır baytlar ve düzenli aralıklar olur; altyazıysa film değildir.
    let written =
        || matches!(buf, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]) && text(buf, by_ext).is_some();
    let film = || {
        let binary = buf.iter().any(control) && !written();
        (binary && transport_stream(buf).is_some()).then_some(Format::Ts)
    };
    let by_content = match open_document(buf) {
        Some(kind) => kind,
        None => heif_brand(buf)
            // Kimi site film parçalarının önüne resim başlığı koyar.
            .or_else(|| film().filter(|f| by_ext == Some(*f)))
            .or_else(|| matroska_doctype(buf))
            .or_else(|| tiff(buf))
            .or_else(|| {
                let kind = from_mime(infer::get(buf)?.mime_type(), by_ext)?;
                // `infer` BMP'yi "BM", GIF'i "GIF", MP3'ü "ID3" ile tanır; metin de öyle başlayabilir.
                let texty = matches!(kind, Format::Pdf | Format::Rtf);
                (texty || buf.iter().any(control)).then_some(kind)
            })
            .or_else(film),
    };
    let format = match by_content {
        Some(f) => f,
        None if looks_like_svg(buf) => Format::Svg,
        None if late_pdf_header(buf, by_ext) => Format::Pdf,
        None => text(buf, by_ext).ok_or(DetectError::Unknown)?,
    };
    Ok(Detected {
        format,
        ext_mismatch: ext.is_some_and(|_| by_ext != Some(format)),
    })
}

/// Metinde bulunmayan baytlar; ikili biçimlerin hepsi başında bunlardan taşır. Ctrl-Z (26) sayılmaz:
/// DOS'ta metnin sonunu gösterir.
fn control(b: &u8) -> bool {
    matches!(b, 0..=8 | 14..=25 | 28..=31)
}

/// Altyazılar ve düz metin. Kodlama ne olursa olsun (eski Windows kodlamaları, UTF-16) aranan
/// işaretler ASCII'dir. Düz metnin işareti yoktur, uzantısından tanınır.
fn text(buf: &[u8], by_ext: Option<Format>) -> Option<Format> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|b| unit(*b)).collect();
        String::from_utf16_lossy(&units).into()
    };
    let text: Cow<str> = match buf {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ if buf.contains(&0) => return None,
        _ => String::from_utf8_lossy(buf),
    };
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let web = text.strip_prefix("WEBVTT");
    if web.is_some_and(|t| t.is_empty() || t.starts_with(char::is_whitespace)) {
        return Some(Format::Vtt);
    }
    let section = |l: &str| {
        let names = ["[Script Info]", "[V4+ Styles]", "[V4 Styles]"];
        names.iter().any(|n| l.trim().eq_ignore_ascii_case(n))
    };
    // Eski Mac'te satır yalnız `\r` ile biter.
    let mut lines = text.split(['\n', '\r']);
    if lines.clone().any(section) {
        return Some(Format::Ass);
    }
    if lines.clone().any(|l| timing::range(l).is_some()) {
        return Some(Format::Srt);
    }
    // Bütün okları yanlış yazılmış dosyayı adı ele verir; `09:00 -> 10:00` başka metinde de geçer.
    let mistyped = |l| timing::mended(l, (0, 0)).is_some();
    if by_ext == Some(Format::Srt) && lines.any(mistyped) {
        return by_ext;
    }
    by_ext.filter(|f| *f == Format::Txt && !text.as_bytes().iter().any(control))
}

/// Başlığının önünde fazladan bayt olan PDF: okuyucular başlığı ilk 1024 baytta arar. PDF'ten söz
/// eden bir metin dosyası karışmasın diye uzantı da `pdf` olmalı.
fn late_pdf_header(buf: &[u8], by_ext: Option<Format>) -> bool {
    by_ext == Some(Format::Pdf) && buf[..buf.len().min(1024)].windows(5).any(|w| w == b"%PDF-")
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
        "application/epub+zip" => Epub,
        "application/zip" => match by_ext {
            Some(f @ (Docx | Pptx | Xlsx | Odt | Ods)) => f,
            _ => return None,
        },
        "application/x-ole-storage" => match by_ext {
            // Parolalı Word, Excel ve PowerPoint belgesi ZIP değil OLE kabıdır; çevirirken söylenir.
            Some(f @ (Doc | Docx | Pptx | Xlsx)) => f,
            _ => return None,
        },
        _ => return None,
    };
    Some(f)
}

/// OpenDocument türünü kendisi yazar: pakette ilk dosya sıkıştırılmamış `mimetype`tır, tek parça
/// XML belgede kök öğenin `office:mimetype` özniteliği. Türü yazılı ama okuyamadığımız (sunum,
/// çizim, ana belge …) belgede iç değer `None`.
fn open_document(buf: &[u8]) -> Option<Option<Format>> {
    let word = |at: usize| {
        Some(usize::from(u16::from_le_bytes([
            *buf.get(at)?,
            buf[at + 1],
        ])))
    };
    let flat;
    let kind: &[u8] = if buf.starts_with(b"PK\x03\x04") && buf.len() > 30 {
        let from = 30 + word(26)? + word(28)?;
        let named = buf[30..].starts_with(b"mimetype") && word(26)? == 8 && word(8)? == 0;
        // Paket küçükse ardından gelen ZIP başlığı da okunur; tür onda biter.
        let rest = buf.get(from..).filter(|_| named)?;
        &rest[..rest.iter().position(|b| *b == b'P').unwrap_or(rest.len())]
    } else {
        flat = String::from_utf8_lossy(&buf[..buf.len().min(16 * 1024)]);
        let at = flat.find("<office:document")?;
        // Kökün önünde yalnız bildirim ve yorum olabilir.
        let head = flat[..at].trim_start_matches('\u{feff}').trim_start();
        let tags = || head.match_indices('<').map(|(i, _)| &head[i + 1..]);
        if !head.is_empty() && !head.starts_with('<') || tags().any(|t| !t.starts_with(['?', '!']))
        {
            return None;
        }
        let tag = flat[at..].split('>').next()?;
        let value = tag.split_once("office:mimetype=")?.1;
        value.split(['"', '\'']).nth(1)?.as_bytes()
    };
    let kind = kind
        .trim_ascii()
        .strip_prefix(b"application/vnd.oasis.opendocument.")?;
    Some(match kind {
        b"text" | b"text-template" | b"text-web" => Some(Format::Odt),
        b"spreadsheet" | b"spreadsheet-template" => Some(Format::Ods),
        _ => None,
    })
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

/// `infer` 9. baytı `C` ya da 10. baytı `R` olan TIFF'i tanımaz (Canon CR2'nin ikisi birden öyledir);
/// taramalarda görüntü verisi çoğunlukla tam orada başlar, yaklaşık 130 dosyadan birinde denk gelir.
fn tiff(buf: &[u8]) -> Option<Format> {
    let magic = buf.starts_with(b"II*\0") || buf.starts_with(b"MM\0*");
    (magic && buf.get(8..10).is_some_and(|b| b != b"CR")).then_some(Format::Tiff)
}

/// MPEG-TS'nin başlığı yoktur: her 188 baytta bir (kamera ve Blu-ray kaydında 192, alıcı dökümünde 204) paket başı
/// `0x47` durur. Kayıt yayının ortasından başlayabildiği, indirilen dosyanın önünde başka baytlar olabildiği için ilk
/// paket aranır; yeri ve paketlerin boyu döner.
pub(crate) fn transport_stream(buf: &[u8]) -> Option<(usize, usize)> {
    // Dördüncü bayttaki iki bit paketin ne taşıdığını söyler. İkisi yalnız doldurma paketinde (1FFF) birden boş
    // olabilir: art arda gelen "G"ler böyle elenir.
    let head = |at: usize| match buf.get(at..at + 4)? {
        h @ [0x47, hi, lo, b] => (b & 0x30 != 0 || (hi | 0xE0, *lo) == (0xFF, 0xFF)).then_some(h),
        _ => None,
    };
    let start = |at: usize| {
        let first = head(at)?;
        let next = |size: usize| (1..5).map(move |n| at + n * size);
        // Paketlerin sayacı ilerler; hepsinin başı aynıysa bu tek renkli bir resimdir (doldurma paketi değilse).
        let filler = (first[1] | 0xE0, first[2]) == (0xFF, 0xFF);
        let row = |size: &usize| {
            next(*size).all(|at| head(at).is_some())
                && (filler || next(*size).any(|at| head(at) != Some(first)))
        };
        [188, 192, 204].into_iter().find(row).map(|size| (at, size))
    };
    (0..buf.len()).find_map(start)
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
pub(crate) fn ebml_id(buf: &[u8], pos: usize) -> Option<(u32, usize)> {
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
pub(crate) fn ebml_size(buf: &[u8], pos: usize) -> Option<(u64, usize)> {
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
    fn tiff_is_known_whatever_byte_its_picture_starts_with() {
        for rest in [*b"\x43\x00", *b"\x00\x52", *b"\x26\xa0"] {
            for magic in [*b"II*\0", *b"MM\0*"] {
                let buf = [&magic[..], &[0, 1, 0, 0], &rest, &[0; 20]].concat();
                let d = detect_bytes(&buf, Some("tif")).unwrap();
                assert_eq!((d.format, d.ext_mismatch), (Format::Tiff, false));
            }
        }
        // Canon'un ham fotoğrafı TIFF değildir.
        let cr2 = [b"II*\0\x10\0\0\0CR\x02\0".as_slice(), &[0; 20]].concat();
        assert_eq!(detect_bytes(&cr2, Some("cr2")), Err(DetectError::Unknown));
    }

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
    fn subtitles_are_known_by_their_content() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nmerhaba\n";
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nmerhaba\n";
        let ass = "[Script Info]\nScriptType: v4.00+\n\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,merhaba\n";
        let wide = |s: &str, le: bool| -> Vec<u8> {
            let units = std::iter::once(0xFEFF).chain(s.encode_utf16());
            units
                .flat_map(|u| if le { u.to_le_bytes() } else { u.to_be_bytes() })
                .collect()
        };
        for (text, format, ext) in [
            (srt, Format::Srt, "srt"),
            (vtt, Format::Vtt, "vtt"),
            (ass, Format::Ass, "ass"),
        ] {
            let marked = format!("\u{feff}{text}");
            let dos = text.replace('\n', "\r\n");
            // Türkçe Windows kodlaması UTF-8 değildir.
            let old = [text.as_bytes(), b"\n\xfe\xf0\xfd\n"].concat();
            // DOS metnin sonuna Ctrl-Z koyar; bozuk satırlarda başka denetim baytı da olur.
            let ended = [text.as_bytes(), b"\n\x02\r\n\x1a"].concat();
            for bytes in [
                text.as_bytes().to_vec(),
                marked.into_bytes(),
                dos.into_bytes(),
                old,
                ended,
                wide(text, true),
                wide(text, false),
            ] {
                let d = detect_bytes(&bytes, Some(ext)).unwrap();
                assert_eq!((d.format, d.ext_mismatch), (format, false));
                // Adı `.txt` olan altyazı da altyazıdır.
                let d = detect_bytes(&bytes, Some("txt")).unwrap();
                assert_eq!((d.format, d.ext_mismatch), (format, true));
            }
        }
        // Eski Mac satır sonları.
        for (text, format) in [(srt, Format::Srt), (ass, Format::Ass)] {
            let mac = text.replace('\n', "\r");
            assert_eq!(detect_bytes(mac.as_bytes(), None).unwrap().format, format);
        }
        // Boş satırlarla başlayan ve sırası yazılmamış SRT.
        let bare = b"\r\n\r\n00:00:01,000 --> 00:00:02,000\r\nmerhaba";
        assert_eq!(detect_bytes(bare, None).unwrap().format, Format::Srt);
        assert_eq!(
            detect_bytes(b"WEBVTTX\n", Some("vtt")),
            Err(DetectError::Unknown)
        );
    }

    /// Bütün okları `->` ya da `--&gt;` olan gerçek film altyazıları; adı `.srt` ise altyazıdır.
    #[test]
    fn an_srt_with_mistyped_arrows_is_known_by_its_name() {
        for text in [
            &b"1\n00:00:23,000 -> 00:00:24,500\nmerhaba\n"[..],
            b"<html><pre>\n1\n00:01:47,250 --&gt; 00:01:50,500\nmerhaba\n",
        ] {
            let d = detect_bytes(text, Some("srt")).unwrap();
            assert_eq!((d.format, d.ext_mismatch), (Format::Srt, false));
            assert_eq!(detect_bytes(text, Some("log")), Err(DetectError::Unknown));
        }
        // Ders programı düz metin kalır.
        let day = b"09:00 -> 10:00 Matematik\n10:00 -> 11:00 Tarih\n";
        assert_eq!(detect_bytes(day, Some("txt")).unwrap().format, Format::Txt);
    }

    #[test]
    fn plain_text_is_known_only_by_its_name() {
        for text in [
            &b"merhaba"[..],
            b"0:05 merhaba\n\xfe\xf0",
            b"a\tb\r\n\x0c",
            b"DOS'tan kalma\r\n\x1a",
            // BMP, GIF ve MP3 de bu harflerle başlar.
            b"BM raporu\n",
            b"GIF ve PNG\n",
            b"ID3 etiketleri\n",
        ] {
            let d = detect_bytes(text, Some("txt")).unwrap();
            assert_eq!((d.format, d.ext_mismatch), (Format::Txt, false));
            for other in [None, Some("log"), Some("srt")] {
                assert_eq!(detect_bytes(text, other), Err(DetectError::Unknown));
            }
        }
        // İkili veri metin değildir.
        assert_eq!(
            detect_bytes(b"\x01\x02\0\0merhaba", Some("txt")),
            Err(DetectError::Unknown)
        );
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
    fn a_pdf_header_may_come_a_little_late() {
        let late = b"onceki satir\n%PDF-1.4\n";
        assert_eq!(detect_bytes(late, Some("pdf")).unwrap().format, Format::Pdf);
        // PDF'ten söz eden metin PDF değildir.
        assert_eq!(detect_bytes(late, Some("txt")).unwrap().format, Format::Txt);
        assert_eq!(detect_bytes(late, Some("log")), Err(DetectError::Unknown));
        let far = [&[b' '; 1100][..], PDF].concat();
        assert_eq!(detect_bytes(&far, Some("pdf")), Err(DetectError::Unknown));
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

    /// Parolalı belge "bilinmeyen dosya" sayılmaz; parolalı olduğunu çeviren kod söyler.
    #[test]
    fn a_locked_office_file_is_still_an_office_file() {
        let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        ole.resize(4096, 0);
        for (ext, format) in OFFICE.into_iter().chain([("doc", Format::Doc)]) {
            assert_eq!(detect_bytes(&ole, Some(ext)).unwrap().format, format);
        }
        assert_eq!(detect_bytes(&ole, Some("msi")), Err(DetectError::Unknown));
    }

    /// Belgeler, şablonlar ve makrolu hâlleri.
    const OFFICE: [(&str, Format); 14] = [
        ("docx", Format::Docx),
        ("docm", Format::Docx),
        ("dotx", Format::Docx),
        ("dotm", Format::Docx),
        ("xlsx", Format::Xlsx),
        ("xlsm", Format::Xlsx),
        ("xltx", Format::Xlsx),
        ("xltm", Format::Xlsx),
        ("pptx", Format::Pptx),
        ("pptm", Format::Pptx),
        ("ppsx", Format::Pptx),
        ("ppsm", Format::Pptx),
        ("potx", Format::Pptx),
        ("potm", Format::Pptx),
    ];

    /// Pakette asıl parçanın yeri serbesttir: özellikler, küçük resim ya da klasör kaydı ondan önce
    /// gelebilir.
    #[test]
    fn office_files_are_known_whatever_the_order_of_their_parts() {
        fn zip(names: &[&str]) -> Vec<u8> {
            let mut b = vec![];
            for n in names {
                b.extend(b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0");
                b.extend(4u32.to_le_bytes());
                b.extend(4u32.to_le_bytes());
                b.extend((n.len() as u16).to_le_bytes());
                b.extend([0; 2]);
                b.extend(n.as_bytes());
                b.extend(b"<a/>");
            }
            b
        }
        for (ext, format) in OFFICE {
            let main = match format {
                Format::Docx => "word/document.xml",
                Format::Xlsx => "xl/workbook.xml",
                _ => "ppt/presentation.xml",
            };
            for before in [
                &["_rels/.rels"][..],
                &["_rels/.rels", "docProps/app.xml", "docProps/core.xml"],
                &["_rels/.rels", "docProps/thumbnail.jpeg"],
                &["_rels/.rels", "customXml/item1.xml"],
                &["_rels/", "_rels/.rels"],
            ] {
                let names = [&["[Content_Types].xml"], before, &[main]].concat();
                let found = detect_bytes(&zip(&names), Some(ext));
                let want = Detected {
                    format,
                    ext_mismatch: false,
                };
                assert_eq!(found, Ok(want), "{ext}: {names:?}");
            }
        }
    }

    #[test]
    fn generic_zip_needs_office_extension() {
        let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        assert_eq!(detect_bytes(zip, Some("zip")), Err(DetectError::Unknown));
    }

    /// İlk dosyası `mimetype` olan paket; `extra` ZIP başlığının ek alanı.
    fn odf(kind: &str, extra: usize) -> Vec<u8> {
        let body = format!("application/vnd.oasis.opendocument.{kind}");
        let mut b = b"PK\x03\x04\x14\0\0\0\0\0".to_vec();
        b.extend([0; 8]);
        b.extend((body.len() as u32).to_le_bytes());
        b.extend((body.len() as u32).to_le_bytes());
        b.extend(8u16.to_le_bytes());
        b.extend((extra as u16).to_le_bytes());
        b.extend(b"mimetype");
        b.extend(vec![0xAA; extra]);
        b.extend(body.bytes());
        b.extend(b"PK\x03\x04\x14\0\0\0\x08\0");
        b
    }

    #[test]
    fn open_documents_name_their_type() {
        for extra in [0, 28] {
            for (kind, ext, f) in [
                ("text", "odt", Format::Odt),
                ("text-template", "ott", Format::Odt),
                ("spreadsheet", "ods", Format::Ods),
                ("spreadsheet-template", "ots", Format::Ods),
            ] {
                let d = detect_bytes(&odf(kind, extra), Some(ext)).unwrap();
                assert_eq!((d.format, d.ext_mismatch), (f, false), "{kind}");
            }
        }
        // Tür içerikten gelir; uzantı yalnız uyuşmazlığı belirler.
        let d = detect_bytes(&odf("spreadsheet", 0), Some("odt")).unwrap();
        assert_eq!((d.format, d.ext_mismatch), (Format::Ods, true));
        // Sunum, çizim ve başka dosyaları çağıran ana belge metin belgesi sanılmaz.
        for kind in ["presentation", "graphics", "text-master", "base", ""] {
            for ext in ["odt", "ods", "odm"] {
                let r = detect_bytes(&odf(kind, 0), Some(ext));
                assert_eq!(r, Err(DetectError::Unknown), "{kind}");
            }
        }
        // `mimetype` ilk dosya değilse karar uzantınındır.
        let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        assert_eq!(detect_bytes(zip, Some("ods")).unwrap().format, Format::Ods);
        let full = odf("text", 5);
        for n in 1..full.len() {
            let _ = detect_bytes(&full[..n], Some("odt"));
        }
    }

    #[test]
    fn flat_open_documents() {
        let flat = |head: &str, kind: &str| {
            format!("{head}<office:document xmlns:office=\"o\" office:version=\"1.3\" office:mimetype=\"application/vnd.oasis.opendocument.{kind}\"><office:body/></office:document>")
        };
        for head in ["", "\u{feff}", "<?xml version=\"1.0\"?>\n<!-- not -->"] {
            for (kind, ext, f) in [
                ("text", "fodt", Format::Odt),
                ("spreadsheet", "fods", Format::Ods),
            ] {
                let d = detect_bytes(flat(head, kind).as_bytes(), Some(ext)).unwrap();
                assert_eq!((d.format, d.ext_mismatch), (f, false), "{head}{kind}");
            }
        }
        for bad in [
            flat("", "presentation"),
            flat("<svgx/>", "text"),
            flat("merhaba ", "text"),
            "<office:document office:mimetype=\"".into(),
            "<office:document office:mimetype=".into(),
            "<office:document/>".into(),
        ] {
            assert_eq!(
                detect_bytes(bad.as_bytes(), Some("fodt")),
                Err(DetectError::Unknown),
                "{bad}"
            );
        }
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

    /// `n` MPEG-TS paketi: `size` baytta bir, `sync` baytlık önekten sonra `0x47`.
    fn packets(size: usize, sync: usize, n: usize) -> Vec<u8> {
        let byte = |i: usize| match (i % size).checked_sub(sync) {
            Some(0) => 0x47,
            // Sayaç ve "içerik var" işareti.
            Some(3) => 0x10 | (i / size % 16) as u8,
            _ => (i * 7 % 251) as u8,
        };
        (0..n * size).map(byte).collect()
    }

    /// Yayın kaydı ve indirilmiş film (`.ts`), kamera ve Blu-ray (`.mts`, `.m2ts`), alıcı dökümü (204 bayt).
    #[test]
    fn transport_streams_are_known_by_their_packets() {
        for (size, sync, ext) in [
            (188, 0, "ts"),
            (192, 4, "m2ts"),
            (192, 4, "MTS"),
            (204, 0, "ts"),
        ] {
            let d = detect_bytes(&packets(size, sync, 6), Some(ext)).unwrap();
            assert_eq!((d.format, d.ext_mismatch), (Format::Ts, false), "{ext}");
        }
        let format = |b: &[u8], ext| detect_bytes(b, Some(ext)).map(|d| d.format);
        let film = packets(188, 0, 12);
        // Blu-ray kaydedicisi dosyanın başına içeriği yok diye işaretlenmiş boş paketler yazar.
        let mut disc = packets(192, 4, 8);
        for (n, p) in disc.chunks_mut(192).enumerate() {
            p[4..8].copy_from_slice(&[0x47, 0xFF, 0xFF, n as u8]);
        }
        assert_eq!(format(&disc, "m2ts"), Ok(Format::Ts));
        // Kimi bilgisayar alıcısı da başa kendi bilgisini boş paketler hâlinde yazar, sayaç hiç ilerlemez.
        let mut dongle = packets(188, 0, 400);
        for p in dongle.chunks_mut(188) {
            p[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
        }
        assert_eq!(format(&dongle, "ts"), Ok(Format::Ts));
        // Yayının ortasından başlayan kayıt paketin ortasından başlar.
        assert_eq!(format(&film[100..], "ts"), Ok(Format::Ts));
        // Kimi site film parçalarının önüne resim başlığı koyar; indirilen dosya onunla başlar.
        let png = [
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(),
            &[7; 300],
            &film,
        ]
        .concat();
        assert_eq!(format(&png, "ts"), Ok(Format::Ts));
        assert_eq!(format(&png, "png"), Ok(Format::Png));
    }

    /// `.ts` TypeScript kaynağının ve çeviri dosyasının da uzantısıdır; `0x47` metinde "G" harfidir.
    #[test]
    fn text_is_not_a_transport_stream() {
        let code = "export const go = (n: number) => n + 1;\n".repeat(60);
        let gene = "GATTACAGGGTGTGT".repeat(200);
        let table = "G".repeat(4000);
        for text in [code, gene, table] {
            for ext in ["ts", "mts", "fasta"] {
                let kind = detect_bytes(text.as_bytes(), Some(ext));
                assert_eq!(kind, Err(DetectError::Unknown), "{ext}: {:.20}", text);
            }
        }
        // İkili bir dosyada art arda gelen "G"ler ya da tek renkli resim de yayın değildir.
        for dot in [
            &b"G"[..],
            &[0x47, 0x47, 0x47, 0xFF],
            &[0xA0, 0x47, 0x2B, 0xFF],
        ] {
            let picture = [&[0, 0, 2, 0][..], &dot.repeat(2000)].concat();
            let kind = detect_bytes(&picture, Some("tga"));
            assert_eq!(kind, Err(DetectError::Unknown), "{dot:x?}");
        }
        // UTF-16 altyazıda aynı boyda satırlar art arda gelirse aynı harf 188 baytta bir yinelenir.
        let sign = |n: usize| {
            let word = if n.is_multiple_of(2) {
                "假日"
            } else {
                "假期"
            };
            let line = format!("Dialogue: 0,0:01:0{n}.00,0:01:0{n}.90,Sign,,0,0,0,,{word}");
            format!("{line:<93}\n")
        };
        let signs: String = (0..9).map(sign).collect();
        let wide = |s: &str| {
            s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>()
        };
        let ass = [
            &[0xFF, 0xFE][..],
            &wide("[Script Info]\n[Events]\n"),
            &wide(&signs),
        ]
        .concat();
        assert!(transport_stream(&ass).is_some());
        assert_eq!(
            detect_bytes(&ass, Some("ass")).map(|d| d.format),
            Ok(Format::Ass)
        );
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
