use serde::{Deserialize, Serialize};

/// Dosyanın genel türü; arayüzde simge ve gruplama için kullanılır.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Document,
}

/// Tanınan biçimler. Tanınan her biçim henüz dönüştürülemeyebilir; neyin neye dönüştüğü
/// `matrix` modülündedir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Png,
    Jpeg,
    Webp,
    Gif,
    Bmp,
    Tiff,
    Ico,
    Avif,
    Heic,
    Jxl,
    Svg,
    Pdf,
    Mp4,
    Mov,
    Mkv,
    Webm,
    Avi,
    Mp3,
    Wav,
    Flac,
    Ogg,
    M4a,
    Docx,
    Doc,
    Odt,
    Rtf,
    Pptx,
    Xlsx,
}

impl Format {
    pub const ALL: [Format; 28] = [
        Format::Png,
        Format::Jpeg,
        Format::Webp,
        Format::Gif,
        Format::Bmp,
        Format::Tiff,
        Format::Ico,
        Format::Avif,
        Format::Heic,
        Format::Jxl,
        Format::Svg,
        Format::Pdf,
        Format::Mp4,
        Format::Mov,
        Format::Mkv,
        Format::Webm,
        Format::Avi,
        Format::Mp3,
        Format::Wav,
        Format::Flac,
        Format::Ogg,
        Format::M4a,
        Format::Docx,
        Format::Doc,
        Format::Odt,
        Format::Rtf,
        Format::Pptx,
        Format::Xlsx,
    ];

    pub fn kind(self) -> Kind {
        use Format::*;
        match self {
            Png | Jpeg | Webp | Gif | Bmp | Tiff | Ico | Avif | Heic | Jxl | Svg => Kind::Image,
            Pdf => Kind::Pdf,
            Mp4 | Mov | Mkv | Webm | Avi => Kind::Video,
            Mp3 | Wav | Flac | Ogg | M4a => Kind::Audio,
            Docx | Doc | Odt | Rtf | Pptx | Xlsx => Kind::Document,
        }
    }

    /// Çıktı dosyasına verilen uzantı.
    pub fn ext(self) -> &'static str {
        use Format::*;
        match self {
            Png => "png",
            Jpeg => "jpg",
            Webp => "webp",
            Gif => "gif",
            Bmp => "bmp",
            Tiff => "tiff",
            Ico => "ico",
            Avif => "avif",
            Heic => "heic",
            Jxl => "jxl",
            Svg => "svg",
            Pdf => "pdf",
            Mp4 => "mp4",
            Mov => "mov",
            Mkv => "mkv",
            Webm => "webm",
            Avi => "avi",
            Mp3 => "mp3",
            Wav => "wav",
            Flac => "flac",
            Ogg => "ogg",
            M4a => "m4a",
            Docx => "docx",
            Doc => "doc",
            Odt => "odt",
            Rtf => "rtf",
            Pptx => "pptx",
            Xlsx => "xlsx",
        }
    }

    /// Arayüzde gösterilen kısa ad (JPG, PNG …).
    pub fn label(self) -> &'static str {
        use Format::*;
        match self {
            Png => "PNG",
            Jpeg => "JPG",
            Webp => "WEBP",
            Gif => "GIF",
            Bmp => "BMP",
            Tiff => "TIFF",
            Ico => "ICO",
            Avif => "AVIF",
            Heic => "HEIC",
            Jxl => "JXL",
            Svg => "SVG",
            Pdf => "PDF",
            Mp4 => "MP4",
            Mov => "MOV",
            Mkv => "MKV",
            Webm => "WEBM",
            Avi => "AVI",
            Mp3 => "MP3",
            Wav => "WAV",
            Flac => "FLAC",
            Ogg => "OGG",
            M4a => "M4A",
            Docx => "DOCX",
            Doc => "DOC",
            Odt => "ODT",
            Rtf => "RTF",
            Pptx => "PPTX",
            Xlsx => "XLSX",
        }
    }

    /// Uzantıdan biçim; büyük/küçük harf ve eş adlar (jpeg, tif, heif …) kabul edilir.
    pub fn from_ext(ext: &str) -> Option<Format> {
        use Format::*;
        let f = match ext.to_ascii_lowercase().as_str() {
            "png" => Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Jpeg,
            "webp" => Webp,
            "gif" => Gif,
            "bmp" | "dib" => Bmp,
            "tif" | "tiff" => Tiff,
            "ico" => Ico,
            "avif" => Avif,
            "heic" | "heif" => Heic,
            "jxl" => Jxl,
            "svg" => Svg,
            "pdf" => Pdf,
            "mp4" | "m4v" => Mp4,
            "mov" | "qt" => Mov,
            // Yalnızca ses taşıyan Matroska/WebM (`.mka`, `.weba`) aynı kaptır; içinde video
            // yoksa video hedefleri yalnızca sesli bir kap üretir, GIF `noVideo` hatası verir.
            "mkv" | "mka" => Mkv,
            "webm" | "weba" => Webm,
            "avi" => Avi,
            "mp3" => Mp3,
            "wav" | "wave" => Wav,
            "flac" => Flac,
            "ogg" | "oga" | "opus" => Ogg,
            "m4a" | "aac" => M4a,
            "docx" => Docx,
            "doc" => Doc,
            "odt" => Odt,
            "rtf" => Rtf,
            "pptx" => Pptx,
            "xlsx" => Xlsx,
            _ => return None,
        };
        Some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ext_round_trips_for_every_format() {
        for f in Format::ALL {
            assert_eq!(Format::from_ext(f.ext()), Some(f), "{f:?}");
        }
    }

    #[test]
    fn aliases_and_case() {
        assert_eq!(Format::from_ext("JPEG"), Some(Format::Jpeg));
        assert_eq!(Format::from_ext("Tif"), Some(Format::Tiff));
        assert_eq!(Format::from_ext("heif"), Some(Format::Heic));
        assert_eq!(Format::from_ext("exe"), None);
        assert_eq!(Format::from_ext("mka"), Some(Format::Mkv));
        assert_eq!(Format::from_ext("weba"), Some(Format::Webm));
        assert_eq!(Format::from_ext("M4V"), Some(Format::Mp4));
    }

    #[test]
    fn serde_uses_lowercase_names() {
        assert_eq!(serde_json::to_string(&Format::Jpeg).unwrap(), "\"jpeg\"");
        assert_eq!(serde_json::to_string(&Kind::Pdf).unwrap(), "\"pdf\"");
    }
}
